// SPDX-FileCopyrightText: 2026 Open Health Technology Foundation contributors
// SPDX-License-Identifier: AGPL-3.0-or-later WITH LicenseRef-PanicButton-app-store-exception

//! What each device writes to its audit log (SE-05, FR-LOG-001, H06). The
//! gaps these tests leave out are listed under SE-05 in
//! `spec/rule-coverage.md`.

use panic_button::core::io::{AuditEvent, UserAction};
use panic_button::proto::{AudioStatus, EventKind, MsgId, PracticeSettings, Role, Source};
use panic_button_sim::world::{TraceEv, World, WorldEvent, WorldSpec};

use super::WARMUP;

fn audited(w: &World, node: usize) -> Vec<&AuditEvent> {
    w.trace
        .iter()
        .filter(|e| e.node == node)
        .filter_map(|e| match &e.ev {
            TraceEv::Log(a) => Some(a),
            _ => None,
        })
        .collect()
}

/// `node` has exactly one audit entry equal to `want`.
pub(super) fn assert_audited_once(w: &World, node: usize, want: &AuditEvent) {
    let log = audited(w, node);
    let n = log.iter().filter(|e| **e == want).count();
    assert_eq!(n, 1, "node {node}, {want:?}: {log:?}");
}

fn received(w: &World, node: usize, id: MsgId) -> Vec<usize> {
    audited(w, node)
        .into_iter()
        .filter_map(|e| match e {
            AuditEvent::AlarmReceived {
                alarm_id, origin, ..
            } if *alarm_id == id => w.node_of(origin),
            _ => None,
        })
        .collect()
}

/// SE-05: the sender audits the raise, and every other device audits the
/// alarm with its origin. What one device does about an alarm is audited,
/// with its name, on every other device, once however many copies arrive.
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
        for node in 1..4 {
            assert_eq!(received(&w, node, id), vec![0], "node {node}");
        }
    }
    for (alarm_id, by, event) in [
        (first, 1, EventKind::Receipt),
        (first, 2, EventKind::Receipt),
        (first, 3, EventKind::Receipt),
        (first, 1, EventKind::Seen),
        (first, 2, EventKind::Responding),
        (first, 3, EventKind::Resolved),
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

/// SE-05: joining, promotion, settings and removal. A removal is audited on
/// every remaining device, including the admin's own.
#[test]
fn admin_actions_are_audited_with_the_admin_who_took_them() {
    let mut spec = WorldSpec::flat(5, 53);
    spec.nodes[4].enrolled = false;
    let mut w = World::new(spec);
    w.run_until(WARMUP);
    let id = |n| w.device_id(n);
    let (admin, promoted, gone, joiner) = (id(0), id(1), id(3), id(4));

    w.act_now(
        4,
        UserAction::StartJoin {
            practice_hint: None,
        },
    );
    w.run_for(6_000);
    w.act_now(0, UserAction::ApproveJoin { device: joiner });
    w.run_for(6_000);
    w.act_now(4, UserAction::ConfirmJoin);
    w.run_for(30_000);
    let enrolled = AuditEvent::Enrolled {
        practice_name: "Practice 0".into(),
    };
    assert_audited_once(&w, 4, &enrolled);
    let added = AuditEvent::CertAdded {
        device: joiner,
        role: Role::Member,
    };
    assert_audited_once(&w, 0, &added);

    w.act_now(0, UserAction::Promote { device: promoted });
    let added = AuditEvent::CertAdded {
        device: promoted,
        role: Role::Admin,
    };
    assert_audited_once(&w, 0, &added);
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
    assert_audited_once(&w, 2, &AuditEvent::DeviceSettingsAssigned { by: admin });

    w.act_now(
        0,
        UserAction::PublishSettings(PracticeSettings {
            hold_ms: Some(2_000),
            ..Default::default()
        }),
    );
    w.run_for(25_000);
    let version = w.core(0).expect("admin").practice_settings().1;
    let changed = AuditEvent::ConfigChanged { version, by: admin };
    for node in 1..5 {
        assert_audited_once(&w, node, &changed);
    }

    // The new admin, not the first, removes node 3.
    w.act_now(
        1,
        UserAction::Revoke {
            device: gone,
            cascade: true,
            reason: "Left".into(),
        },
    );
    w.run_for(25_000);
    let revoked = AuditEvent::Revoked {
        device: gone,
        cascade: true,
        by: promoted,
    };
    for node in [0, 1, 2, 4] {
        assert_audited_once(&w, node, &revoked);
        assert_audited_once(&w, node, &AuditEvent::EpochChanged { epoch: 1 });
    }
}

/// SE-05: near misses, test alarms, the volume override and clock skew are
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
    let misses: Vec<_> = audited(&w, 0)
        .into_iter()
        .filter(|e| matches!(e, AuditEvent::NearMiss { .. }))
        .collect();
    assert!(
        matches!(misses[..], [AuditEvent::NearMiss { source: Source::Button, duration_ms }] if (600..=800).contains(duration_ms)),
        "{misses:?}"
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
    assert_audited_once(&w, 1, &AuditEvent::VolumeOverride { on: true });
    w.act_now(0, UserAction::Resolve { alarm_id });
    w.run_for(2_000);
    assert_audited_once(&w, 1, &AuditEvent::VolumeOverride { on: false });

    // Node 2's clock jumps ten minutes ahead. Both its next alarm and its
    // next heartbeat show that, and each is audited once.
    w.at(
        w.now,
        WorldEvent::ClockJump {
            node: 2,
            offset: 600_000,
        },
    );
    w.run_for(0);
    w.raise_now(2).expect("raised");
    w.run_for(60_000);
    let fast = w.device_id(2);
    let skews = audited(&w, 0)
        .into_iter()
        .filter(|e| matches!(e, AuditEvent::ClockSkew { device, .. } if *device == fast))
        .count();
    assert_eq!(skews, 2);
}
