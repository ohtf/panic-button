// SPDX-FileCopyrightText: 2026 Open Health Technology Foundation contributors
// SPDX-License-Identifier: AGPL-3.0-or-later WITH LicenseRef-PanicButton-app-store-exception

//! Check individual sends, including the ones lost in transit (R9, H01).

use std::collections::BTreeSet;
use std::net::SocketAddrV4;

use panic_button::core::Input;
use panic_button::core::io::{DropReason, UdpDest, UserAction};
use panic_button::core::time::EPOCH_GRACE;
use panic_button::crypto::{open, verify_signed};
use panic_button::proto::{
    AlarmKind, AlarmRaised, Cbor, CertAnnounce, Envelope, EventKind, MsgId, Payload,
    PracticeSettings, SignedMessage, Source, SyncRequest, limits::UDP_MAX, want,
};
use panic_button_sim::world::{Destination, PORT, World, WorldEvent, WorldSpec};

use super::{WARMUP, attacker, forged, sender_delivered};

/// These scenarios use a single practice and its original group key.
fn payload(w: &World, bytes: &[u8]) -> Payload {
    let (signed, arrived_open) = match Envelope::from_cbor(bytes).expect("envelope") {
        Envelope::Sealed(env) => (
            open(&w.practices[0].group_key, &env).expect("practice key"),
            false,
        ),
        Envelope::Open(env) => (
            SignedMessage::from_cbor(&env.payload).expect("signed message"),
            true,
        ),
    };
    verify_signed(&signed, arrived_open)
        .expect("signature")
        .payload
}

pub(super) fn request_to(w: &World, source: SocketAddrV4) -> SyncRequest {
    w.watched
        .iter()
        .filter(|p| p.dest == Destination::Udp(UdpDest::Unicast(source)))
        .find_map(|p| match payload(w, &p.bytes) {
            Payload::SyncRequest(r) => Some(r),
            _ => None,
        })
        .expect("a sync request back to the source")
}

/// P1, P9, H01: late starters need the older neighbour's address before
/// it restarts and loses theirs. Only unicast works after the restart.
#[test]
fn discovery_survives_a_restart_after_group_traffic_stops() {
    for multicast in [false, true] {
        let mut spec = WorldSpec::flat(3, 31);
        spec.segments[0].multicast_ok = multicast;
        spec.segments[0].broadcast_ok = !multicast;
        spec.nodes[1].start_at = 2_000;
        spec.nodes[2].start_at = 2_100;
        let mut w = World::new(spec);
        w.run_until(1_000);
        w.watch = vec![0];
        w.run_until(8_000);
        for group in [UdpDest::Multicast, UdpDest::Broadcast] {
            let replies: Vec<_> = w
                .watched
                .iter()
                .filter(|p| {
                    p.dest == Destination::Udp(group) && w.classify(&p.bytes) == "Heartbeat"
                })
                .map(|p| p.t)
                .collect();
            assert_eq!(
                replies.len(),
                1,
                "both arrivals share one round: {replies:?}"
            );
            assert!((3_000..=4_005).contains(&replies[0]));
        }

        w.at(8_100, WorldEvent::Crash(0));
        w.at(
            9_000,
            WorldEvent::SegmentFlags {
                segment: 0,
                multicast_ok: false,
                broadcast_ok: false,
                client_isolation: false,
            },
        );
        w.at(10_000, WorldEvent::Restart(0));
        w.run_until(90_000);
        let id = w.raise_now(1).expect("raise");
        w.run_for(2_000);
        super::delivered_within(&w, &id, 90_000, 2_000, [0, 2]);
    }
}

/// PR-44: one peer answers at once, one sleeps through the first retry
/// and one sleeps through both. A Receipt stops retries for that peer only.
#[test]
fn tcp_retries_only_for_missing_receipts() {
    let mut w = World::new(WorldSpec::flat(4, 47));
    w.at(WARMUP, WorldEvent::Sleep(2));
    w.at(WARMUP, WorldEvent::Sleep(3));
    w.at(WARMUP + 2_100, WorldEvent::Wake(2));
    w.run_until(WARMUP);
    w.watch = vec![0];
    let id = w.raise_now(0).expect("raised");
    w.run_for(2_000);
    assert_eq!(sender_delivered(&w, 0, &id), 1);
    w.run_until(WARMUP + 9_999);
    assert_eq!(sender_delivered(&w, 0, &id), 2);
    w.run_until(WARMUP + 30_000);
    for (peer, expected) in [
        (1, vec![0]),
        (2, vec![0, 2_000]),
        (3, vec![0, 2_000, 10_000]),
    ] {
        let addr = SocketAddrV4::new(w.ip(peer, 0).expect("peer address"), PORT);
        let times: Vec<_> = w
            .watched
            .iter()
            .filter(|p| p.dest == Destination::Tcp(addr))
            .filter(
                |p| matches!(payload(&w, &p.bytes), Payload::AlarmRaised(a) if a.alarm_id == id),
            )
            .map(|p| p.t - WARMUP)
            .collect();
        assert_eq!(times, expected, "TCP sends to peer {peer}");
    }
}

/// PR-45: malformed envelopes have their own diagnostic, separate from
/// incompatible versions and messages we could not decrypt.
#[test]
fn malformed_envelopes_are_counted() {
    let mut w = World::new(WorldSpec::flat(1, 48));
    w.run_until(WARMUP);
    for bytes in [vec![], vec![0xa1, 0x00], vec![0xff]] {
        w.inject(w.now, 0, attacker(), bytes);
    }
    w.run_for(0);
    let core = w.core(0).expect("receiver");
    assert_eq!(core.diagnostics().get(&DropReason::Decode), Some(&3));
    assert!(core.alarm_views(w.wall_of(0)).is_empty());
}

/// PR-46: an alarm from a member whose certificate has not arrived must
/// prompt an immediate request. Only a timely certificate releases it.
#[test]
fn an_alarm_waits_30_seconds_for_its_senders_certificate() {
    for delay in [29_999, 30_001] {
        let mut spec = WorldSpec::flat(2, 49);
        // Deliver the alarm and certificate ourselves, with no other copies.
        spec.nodes[1].start_at = WARMUP + 60_000;
        let mut w = World::new(spec);
        w.run_until(WARMUP);
        let id = MsgId([0x56; 16]);
        let alarm = forged::sealed(
            &w,
            1,
            0x56,
            Payload::AlarmRaised(AlarmRaised {
                alarm_id: id,
                kind: AlarmKind::Help,
                drill: false,
                room: "Room 1".into(),
                user_display: "User 1".into(),
                device_label: "N1".into(),
                source: Source::Button,
            }),
        );
        let certs = forged::sealed(
            &w,
            1,
            0x57,
            Payload::CertAnnounce(CertAnnounce {
                certs: w.persisted(1).certs.clone(),
            }),
        );
        w.watch = vec![0];
        w.inject(WARMUP, 0, attacker(), alarm);
        w.inject(WARMUP + delay, 0, attacker(), certs);
        w.run_for(0);
        assert_ne!(request_to(&w, attacker()).want & want::CERTS, 0);
        w.run_until(WARMUP + 29_998);
        assert!(!w.shown(&id).contains_key(&0));
        w.run_until(WARMUP + 31_000);
        let core = w.core(0).expect("receiver");
        assert!(
            core.trust()
                .expect("trust")
                .is_member(&w.device_id(1), w.wall_of(0))
        );
        let drops = core
            .diagnostics()
            .get(&DropReason::UnknownCert)
            .copied()
            .unwrap_or(0);
        if delay < 30_000 {
            assert_eq!(w.shown(&id).get(&0), Some(&(WARMUP + delay)));
            assert_eq!(drops, 0);
        } else {
            assert!(!w.shown(&id).contains_key(&0));
            assert_eq!(drops, 1);
        }
    }
}

/// PR-74, PR-75: the relay forwards the same request to both peers.
/// Only an intended recipient can reply or ask for missing alarms in return.
#[test]
fn relay_sync_replies_and_reverse_requests_follow_the_address_and_digest() {
    let mut spec = WorldSpec::flat(3, 50);
    spec.segments[0].client_isolation = true;
    spec.relays = 1;
    for node in &mut spec.nodes {
        node.relays = vec![0];
    }
    let mut w = World::new(spec);
    w.run_until(WARMUP);
    w.watch = vec![1, 2];
    let common = w.core(0).expect("requester").digests(w.wall_of(0)).0;
    let target = w.device_id(1);
    for (id, to, digest, expected_replies, expected_back) in [
        (0x58, None, common, vec![1, 2], vec![]),
        (0x59, Some(target), [0x11; 16], vec![1], vec![1]),
        // Same mismatch with a new id: the reverse request is rate limited.
        (0x5a, Some(target), [0x11; 16], vec![1], vec![]),
    ] {
        let bytes = forged::sealed(
            &w,
            0,
            id,
            Payload::SyncRequest(SyncRequest {
                want: want::CERTS,
                ids: vec![],
                since: None,
                to,
                alarm_digest: Some(digest),
            }),
        );
        w.watched.clear();
        for node in [1, 2] {
            w.inject_input(
                w.now,
                node,
                Input::RelayFrame {
                    relay: 0,
                    bytes: bytes.clone(),
                },
            );
        }
        // Inspect the immediate replies before they in turn reach the relay.
        w.run_for(0);
        let mut replies = Vec::new();
        let mut back = Vec::new();
        for p in &w.watched {
            match payload(&w, &p.bytes) {
                Payload::SyncResponse(_) => {
                    assert_eq!(p.dest, Destination::Relay);
                    replies.push(p.node);
                }
                Payload::SyncRequest(r) => {
                    assert_eq!(p.dest, Destination::Relay);
                    assert_eq!(r.to, Some(w.device_id(0)));
                    assert_eq!(r.want, want::OPEN_ALARMS | want::RECENT_ALARM_EVENTS);
                    back.push(p.node);
                }
                _ => {}
            }
        }
        assert_eq!(replies, expected_replies, "request {id}");
        assert_eq!(back, expected_back, "request {id}");
    }
}

/// SE-34: after a rotation, an alarm is also sealed in the previous epoch for
/// a valid peer that still advertises it, but only until `EPOCH_GRACE` ends.
#[test]
fn copies_in_the_previous_epoch_stop_after_the_grace_period() {
    for (age, expected) in [(EPOCH_GRACE, vec![0, 1]), (EPOCH_GRACE + 1, vec![1])] {
        let mut w = World::new(WorldSpec::flat(4, 51));
        w.run_until(WARMUP);
        // Node 3 misses the rotation but its last heartbeat is still fresh.
        w.at(w.now, WorldEvent::Crash(3));
        w.run_for(0);
        let revoked = w.device_id(2);
        w.act_now(
            0,
            UserAction::Revoke {
                device: revoked,
                cascade: false,
                reason: "Left".into(),
            },
        );
        w.run_for(1_000);
        // Measure from when the sender adopted the key, not when the
        // admin rotated it. Only advance the sender's wall clock.
        let adopted = w
            .persisted(1)
            .group_keys
            .iter()
            .find(|k| k.epoch == 1)
            .expect("node 1 received the new key")
            .at;
        let offset = i64::try_from(adopted + age - w.wall_of(1)).expect("offset");
        w.at(w.now, WorldEvent::ClockJump { node: 1, offset });
        w.run_for(0);
        w.watch = vec![1];
        let id = w.raise_now(1).expect("raised");
        let mut epochs = BTreeSet::new();
        for p in &w.watched {
            let Envelope::Sealed(env) = Envelope::from_cbor(&p.bytes).expect("envelope") else {
                continue;
            };
            let key = w
                .persisted(1)
                .group_keys
                .iter()
                .find(|k| k.epoch == env.epoch)
                .expect("sender holds the advertised key");
            let signed = open(&key.key, &env).expect("open");
            let body = verify_signed(&signed, false).expect("signature");
            if matches!(body.payload, Payload::AlarmRaised(a) if a.alarm_id == id) {
                epochs.insert(env.epoch);
            }
        }
        assert_eq!(epochs, expected.into_iter().collect(), "key age {age} ms");
    }
}

/// PR-38, H01: a peer learns the bound TCP port from the heartbeat and
/// uses it for alarms and receipts. UDP still uses the configured port.
#[test]
fn heartbeats_advertise_the_bound_tcp_port() {
    let mut spec = WorldSpec::flat(2, 51);
    let port = 49152;
    spec.nodes[1].tcp_port = port;
    let mut w = World::new(spec);
    w.watch = vec![1];
    w.run_until(WARMUP);
    let advertised = w.watched.iter().find_map(|p| match payload(&w, &p.bytes) {
        Payload::Heartbeat(h) => Some(h.tcp_port),
        _ => None,
    });
    assert_eq!(advertised, Some(port));
    assert_eq!(w.core(1).expect("receiver").config().port, PORT);

    w.watch = vec![0];
    w.watched.clear();
    let to = SocketAddrV4::new(w.ip(1, 0).expect("receiver"), port);
    let id = w.raise_now(0).expect("raised");
    assert!(w.watched.iter().any(|p| {
        p.dest == Destination::Tcp(to)
            && matches!(payload(&w, &p.bytes), Payload::AlarmRaised(a) if a.alarm_id == id)
    }));
    w.run_for(100);

    // Miss the first receipt. A unicast retry prompts a direct reply to
    // the origin's listener before the next group resend at 3 s (ADR 0013).
    let reverse = w.raise_now(1).expect("raise from fallback port");
    w.at(w.now + 1, WorldEvent::Sleep(1));
    w.at(w.now + 1_500, WorldEvent::Wake(1));
    w.run_for(1_400);
    assert_eq!(sender_delivered(&w, 1, &reverse), 0);
    w.watched.clear();
    w.run_for(1_000);
    assert!(w.watched.iter().any(|p| {
        p.dest == Destination::Tcp(to)
            && matches!(payload(&w, &p.bytes), Payload::AlarmEvent(e)
                if e.alarm_id == reverse && e.event == EventKind::Receipt)
    }));
    assert_eq!(sender_delivered(&w, 1, &reverse), 1);
}

/// PR-76: before its first heartbeat, the joining computer tells the admin
/// where to send an approval that is too large for a datagram.
#[test]
fn join_request_routes_a_large_approval_to_the_bound_tcp_port() {
    for port in [PORT, 49153] {
        let mut spec = WorldSpec::flat(2, 52);
        spec.nodes[1].enrolled = false;
        spec.nodes[1].tcp_port = port;
        spec.nodes[1].seeds = vec![0];
        let mut w = World::new(spec);
        w.run_until(WARMUP);
        let settings = PracticeSettings {
            seed_peers: Some(
                (1..=60)
                    .map(|i| format!("seed-{i}.surgery.invalid:{PORT}"))
                    .collect(),
            ),
            ..Default::default()
        };
        w.act_now(0, UserAction::PublishSettings(settings.clone()));
        w.watch = vec![1];
        w.act_now(
            1,
            UserAction::StartJoin {
                practice_hint: None,
            },
        );
        let admin = SocketAddrV4::new(w.ip(0, 0).expect("admin"), PORT);
        assert!(w.watched.iter().any(|p| {
            p.dest == Destination::Udp(UdpDest::Unicast(admin))
                && matches!(payload(&w, &p.bytes), Payload::JoinRequest(r) if r.tcp_port == Some(port))
        }));
        w.run_for(100);
        w.watch = vec![0];
        w.watched.clear();
        let device = w.device_id(1);
        w.act_now(0, UserAction::ApproveJoin { device });
        let mut approvals = w.watched.iter().filter(
            |p| matches!(payload(&w, &p.bytes), Payload::JoinApproval(a) if a.recipient == device),
        );
        let approval = approvals.next().expect("approval");
        assert!(approvals.next().is_none(), "only one approval");
        assert!(approval.bytes.len() > UDP_MAX);
        let to = SocketAddrV4::new(w.ip(1, 0).expect("joining computer"), port);
        assert_eq!(approval.dest, Destination::Tcp(to));

        w.run_for(100);
        w.act_now(1, UserAction::ConfirmJoin);
        let joined = w.core(1).expect("joining computer");
        assert!(joined.is_enrolled(), "port {port}");
        assert_eq!(joined.practice_settings().0, settings);
    }
}
