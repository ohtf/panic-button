// SPDX-FileCopyrightText: 2026 Open Health Technology Foundation contributors
// SPDX-License-Identifier: AGPL-3.0-or-later WITH LicenseRef-PanicButton-app-store-exception

//! Check individual sends, including the ones lost in transit (R9, H01).

use std::net::SocketAddrV4;

use panic_button::core::Input;
use panic_button::core::io::{DropReason, UdpDest, UserAction};
use panic_button::core::time::{EPOCH_GRACE, MINUTE};
use panic_button::crypto::{open, verify_signed};
use panic_button::proto::{
    AlarmKind, AlarmRaised, AudioStatus, Cbor, CertAnnounce, Envelope, Heartbeat, MsgId, Payload,
    Platform, SessionState, Source, StatusLevel, SyncRequest, want,
};
use panic_button_sim::world::{Destination, PORT, World, WorldEvent, WorldSpec};

use super::{WARMUP, attacker, forged, sender_delivered};

/// These scenarios use a single practice and its original group key.
fn payload(w: &World, bytes: &[u8]) -> Payload {
    let Envelope::Sealed(env) = Envelope::from_cbor(bytes).expect("envelope") else {
        panic!("expected a sealed message");
    };
    let signed = open(&w.practices[0].group_key, &env).expect("practice key");
    verify_signed(&signed, false).expect("signature").payload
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
    for (since_rotation, expect_old) in
        [(EPOCH_GRACE - MINUTE, true), (EPOCH_GRACE + MINUTE, false)]
    {
        let mut w = World::new(WorldSpec::flat(4, 51));
        w.run_until(WARMUP);
        // Node 3 misses the rotation. Its heartbeat is injected below, so
        // that it never answers and never gets the new key.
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
        w.run_for(20_000);
        assert_eq!(w.core(1).and_then(|c| c.current_epoch()), Some(1));
        let heartbeat = forged::sealed(
            &w,
            3,
            0x5b,
            Payload::Heartbeat(Heartbeat {
                label: "N3".into(),
                room: "Room 3".into(),
                user_display: String::new(),
                app_version: "0".into(),
                proto_version: 1,
                platform: Platform::Other(0),
                tcp_port: PORT,
                addrs: vec![],
                capabilities: 0,
                audio: AudioStatus::default(),
                session: SessionState::Active,
                status: StatusLevel::Green,
                cert_serial: Default::default(),
                epoch: 0,
                alarm_digest: [0; 16],
                state_digest: [0; 16],
                near_miss_24h: 0,
                uptime_s: 0,
            }),
        );
        // Heard within the grace period in both cases: the peer is still
        // reachable when the clock moves on.
        w.inject(w.now, 1, attacker(), heartbeat);
        w.run_for(0);
        let offset = i64::try_from(since_rotation).expect("offset");
        for node in 0..2 {
            w.at(w.now, WorldEvent::ClockJump { node, offset });
        }
        w.run_for(0);
        w.watch = vec![1];
        w.raise_now(1).expect("raised");
        w.run_for(1_000);
        // Count what node 1 sends that the old key opens as an alarm, and
        // the rest, which is sealed in the new epoch or not sealed at all.
        let old_key = &w.practices[0].group_key;
        let (mut old, mut new) = (0, 0);
        for p in &w.watched {
            let Ok(Envelope::Sealed(env)) = Envelope::from_cbor(&p.bytes) else {
                continue;
            };
            match open(old_key, &env) {
                Ok(signed) => {
                    let body = verify_signed(&signed, false).expect("signature");
                    old += usize::from(matches!(body.payload, Payload::AlarmRaised(_)));
                }
                Err(_) => new += 1,
            }
        }
        assert!(new > 0, "the alarm goes out in the new epoch");
        assert_eq!(old > 0, expect_old, "{since_rotation} ms after rotation");
    }
}
