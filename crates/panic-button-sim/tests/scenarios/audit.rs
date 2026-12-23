// SPDX-FileCopyrightText: 2026 Open Health Technology Foundation contributors
// SPDX-License-Identifier: AGPL-3.0-or-later WITH LicenseRef-PanicButton-app-store-exception

//! Audit events emitted by each device (SE-05, FR-LOG-001, H06).
//! See `spec/rule-coverage.md` for gaps in the audit log.

use panic_button::core::io::{AuditEvent, UserAction};
use panic_button::core::time::MINUTE;
use panic_button::proto::{AudioStatus, EventKind, PracticeSettings, Role, Source};
use panic_button_sim::world::{TraceEv, World, WorldEvent, WorldSpec};

use super::WARMUP;

pub(super) fn entries(w: &World, node: usize) -> impl Iterator<Item = &AuditEvent> {
    w.trace
        .iter()
        .filter(move |e| e.node == node)
        .filter_map(|e| match &e.ev {
            TraceEv::Log(a) => Some(a),
            _ => None,
        })
}

/// `node` has exactly one audit entry equal to `want`.
pub(super) fn assert_audited_once(w: &World, node: usize, want: &AuditEvent) {
    let count = entries(w, node).filter(|e| *e == want).count();
    assert_eq!(
        count,
        1,
        "node {node}, {want:?}: {:?}",
        entries(w, node).collect::<Vec<_>>()
    );
}

/// SE-05: the sender audits the raise, and every other device audits the
/// alarm with its origin. Retransmissions must not duplicate entries.
#[test]
fn alarms_and_responses_are_audited_on_every_other_device() {
    let mut w = World::new(WorldSpec::flat(4, 52));
    w.run_until(WARMUP);
    let first = w.raise_now(0).expect("raised");
    w.run_for(2_000);
    w.act_now(1, UserAction::Seen { alarm_id: first });
    w.act_now(2, UserAction::Respond { alarm_id: first });
    w.run_for(2_000);
    w.act_now(3, UserAction::Resolve { alarm_id: first });
    w.run_for(5_000);
    let second = w.raise_now(0).expect("raised");
    w.run_for(2_000);
    w.act_now(0, UserAction::Cancel { alarm_id: second });
    w.run_for(30_000);

    for id in [first, second] {
        let raised = AuditEvent::AlarmRaised {
            alarm_id: id,
            source: Source::Button,
            drill: false,
        };
        assert_audited_once(&w, 0, &raised);
    }
    let origin = w.device_id(0);
    for node in 1..4 {
        let received: Vec<_> = entries(&w, node)
            .filter_map(|e| match e {
                AuditEvent::AlarmReceived {
                    alarm_id, origin, ..
                } => Some((*alarm_id, *origin)),
                _ => None,
            })
            .collect();
        assert_eq!(received, [(first, origin), (second, origin)], "node {node}");
    }
    for (alarm_id, by, event) in [
        (first, 1, EventKind::Receipt),
        (first, 2, EventKind::Receipt),
        (first, 3, EventKind::Receipt),
        (first, 1, EventKind::Seen),
        (first, 2, EventKind::Responding),
        (first, 3, EventKind::Resolved),
        (second, 1, EventKind::Receipt),
        (second, 2, EventKind::Receipt),
        (second, 3, EventKind::Receipt),
        (second, 0, EventKind::Cancelled),
    ] {
        let want = AuditEvent::AlarmEvent {
            alarm_id,
            by: w.device_id(by),
            event,
        };
        for node in (0..4).filter(|n| *n != by) {
            assert_audited_once(&w, node, &want);
        }
    }
}

/// SE-05: promotion, settings and removal. A removal is audited on
/// every remaining device, including the admin's own.
#[test]
fn admin_actions_are_audited_with_the_admin_who_took_them() {
    let mut w = World::new(WorldSpec::flat(4, 53));
    w.run_until(WARMUP);
    let admin = w.device_id(0);
    let promoted = w.device_id(1);
    let gone = w.device_id(3);

    w.act_now(0, UserAction::Promote { device: promoted });
    w.run_for(5_000);

    w.act_now(
        0,
        UserAction::AssignDeviceSettings {
            device: w.device_id(2),
            label: None,
            room: Some("Room 9".into()),
        },
    );
    w.run_for(25_000);

    w.act_now(
        0,
        UserAction::PublishSettings(PracticeSettings {
            hold_ms: Some(2_000),
            ..Default::default()
        }),
    );
    w.run_for(25_000);
    let version = w.core(0).expect("admin").practice_settings().1;

    // The newly promoted admin removes node 3.
    w.act_now(
        1,
        UserAction::Revoke {
            device: gone,
            cascade: true,
            reason: "Left".into(),
        },
    );
    w.run_for(25_000);
    let added = AuditEvent::CertAdded {
        device: promoted,
        role: Role::Admin,
    };
    assert_audited_once(&w, 0, &added);
    assert_audited_once(&w, 2, &AuditEvent::DeviceSettingsAssigned { by: admin });
    let changed = AuditEvent::ConfigChanged { version, by: admin };
    for node in 1..4 {
        assert_audited_once(&w, node, &changed);
    }
    let revoked = AuditEvent::Revoked {
        device: gone,
        cascade: true,
        by: promoted,
    };
    for node in 0..3 {
        assert_audited_once(&w, node, &revoked);
        assert_audited_once(&w, node, &AuditEvent::EpochChanged { epoch: 1 });
    }
}

/// SE-05: near misses, test alarms and volume overrides are
/// audited on the device they happen on.
#[test]
fn local_events_are_audited_on_their_own_device() {
    let mut spec = WorldSpec::flat(3, 54);
    spec.nodes[1].override_available = true;
    spec.nodes[1].audio = AudioStatus {
        output_present: true,
        muted: true,
        volume_pct: 0,
    };
    let mut w = World::new(spec);
    w.run_until(WARMUP);

    let source = Source::Button;
    w.act_now(
        0,
        UserAction::HoldStart {
            source,
            practice: false,
        },
    );
    w.run_for(700);
    w.act_now(0, UserAction::HoldEnd { source });
    w.run_for(1_000);
    let misses: Vec<_> = entries(&w, 0)
        .filter(|e| matches!(e, AuditEvent::NearMiss { .. }))
        .collect();
    assert_eq!(
        misses,
        [&AuditEvent::NearMiss {
            source,
            duration_ms: 700
        }]
    );
    assert!(w.last_alarm_of(0).is_none());

    w.act_now(0, UserAction::RunDrill);
    let drill = w.last_alarm_of(0).expect("test alarm");
    w.run_for(70_000);
    let raised = AuditEvent::AlarmRaised {
        alarm_id: drill,
        source: Source::Cli,
        drill: true,
    };
    assert_audited_once(&w, 0, &raised);
    let completed = AuditEvent::DrillCompleted {
        alarm_id: drill,
        received: 2,
        expected: 2,
    };
    assert_audited_once(&w, 0, &completed);

    let alarm_id = w.raise_now(0).expect("raised");
    w.run_for(2_000);
    w.act_now(0, UserAction::Resolve { alarm_id });
    w.run_for(2_000);
    let overrides: Vec<_> = entries(&w, 1)
        .filter_map(|e| match e {
            AuditEvent::VolumeOverride { on } => Some(*on),
            _ => None,
        })
        .collect();
    assert_eq!(overrides, [true, false]);
}

/// SE-05: repeated heartbeats from a fast clock produce one warning.
/// A subsequent alarm gets its own warning, even when retransmitted.
#[test]
fn clock_skew_is_audited_once_per_peer_and_once_per_alarm() {
    let mut spec = WorldSpec::flat(2, 55);
    // Fix the transit time so we can check the measured offset exactly.
    spec.segments[0].latency_min = 1;
    spec.segments[0].latency_max = 1;
    let mut w = World::new(spec);
    w.run_until(WARMUP);
    let ahead = 10 * MINUTE;
    w.at(
        w.now,
        WorldEvent::ClockJump {
            node: 1,
            offset: ahead as i64,
        },
    );
    let warnings = |w: &World| {
        entries(w, 0)
            .filter_map(|e| match e {
                AuditEvent::ClockSkew { device, ahead_ms } => Some((*device, *ahead_ms)),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let skew = (w.device_id(1), ahead - 1);
    w.run_for(MINUTE);
    assert_eq!(warnings(&w), [skew], "heartbeats");
    w.raise_now(1).expect("raised");
    w.run_for(MINUTE);
    assert_eq!(warnings(&w), [skew, skew], "heartbeats and alarm");
}
