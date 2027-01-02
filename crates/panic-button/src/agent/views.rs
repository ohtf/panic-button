// SPDX-FileCopyrightText: 2026 Open Health Technology Foundation contributors
// SPDX-License-Identifier: AGPL-3.0-or-later WITH LicenseRef-PanicButton-app-store-exception

//! JSON views for the control API. Stable field names; no secrets.

use crate::core::io::{AlarmPhase, AlarmView, LocalAck, SenderPhase, UiEvent};
use crate::core::peers::PeerClass;
use crate::core::{Core, Mono};
use crate::proto::{Role, StatusLevel};
use serde_json::{Value, json};

fn level(l: StatusLevel) -> &'static str {
    match l {
        StatusLevel::Green => "green",
        StatusLevel::Amber => "amber",
        StatusLevel::Red => "red",
        StatusLevel::Other(_) => "unknown",
    }
}

pub fn status(core: &Core, _now: Mono, wall: u64) -> Value {
    let st = core.status();
    let me = core.device_id();
    // A removed device still has its practice record. Only a current
    // member can use the tray's room editor (H09).
    let role = core.trust().and_then(|t| t.role(&me, wall));
    let config = core.config();
    json!({
        "device": me.to_hex(),
        "admin": role == Some(Role::Admin),
        "room": config.room,
        "room_editable": role.is_some() && !config.room_locked,
        "device_short": core.device_id().short(),
        "enrolled": core.is_enrolled(),
        "practice": core.practice().map(|p| p.name.clone()),
        "epoch": core.current_epoch(),
        "level": st.map(|s| level(s.level)),
        "summary": st.map(|s| s.summary()),
        "reasons": st.map(|s| s.reasons.iter().map(|r| r.text()).collect::<Vec<_>>()).unwrap_or_default(),
        "direct": st.map(|s| s.direct),
        "via_relay": st.map(|s| s.via_relay),
    })
}

fn class(c: PeerClass) -> &'static str {
    match c {
        PeerClass::LanGroup => "lan",
        PeerClass::UnicastOnly => "unicast",
        PeerClass::RelayOnly => "relay",
        PeerClass::Indirect => "indirect",
        PeerClass::Stale => "stale",
    }
}

fn reported_version(hb: &crate::proto::Heartbeat) -> Option<&str> {
    let version = hb.app_version.trim();
    (!version.is_empty()).then_some(version)
}

pub fn peers(core: &Core, now: Mono, wall: u64) -> Value {
    let member = |d| core.trust().is_some_and(|t| t.is_member(d, wall));
    Value::Array(
        core.peers()
            .iter()
            .map(|p| {
                let hb = p.heartbeat.as_ref();
                json!({
                    "device": p.device_id.to_hex(),
                    "device_short": p.device_id.short(),
                    "member": member(&p.device_id),
                    "label": hb.map(|h| h.label.clone()),
                    "room": hb.map(|h| h.room.clone()),
                    "user": hb.map(|h| h.user_display.clone()),
                    "path": class(p.class(now)),
                    "last_heard_ms": p.last_heard().map(|t| now.since(t)),
                    "app_version": hb.and_then(reported_version),
                    "audio_ok": p.audio().map(|a| a.ok()),
                })
            })
            .collect(),
    )
}

fn name_or_someone(n: &str) -> &str {
    if n.trim().is_empty() { "someone" } else { n }
}

pub fn alarm(v: &AlarmView) -> Value {
    let (state, by, at) = match &v.state {
        AlarmPhase::Open => ("open", None, None),
        AlarmPhase::Resolved { by, at } => ("resolved", Some(by.clone()), Some(*at)),
        AlarmPhase::Cancelled { at } => ("cancelled", None, Some(*at)),
        AlarmPhase::Expired => ("expired", None, None),
    };
    json!({
        "alarm_id": v.alarm_id.to_hex(),
        "origin": v.origin.to_hex(),
        "own": v.own,
        "drill": v.drill,
        "room": v.room,
        "user": v.user_display,
        "device_label": v.device_label,
        "raised_at": v.raised_at,
        "state": state,
        "resolved_by": by.filter(|n| !n.is_empty()),
        "closed_at": at,
        "delivered": v.delivered,
        // Older versions send an empty name when nobody is signed in.
        "coming": v.coming.iter().map(|n| name_or_someone(n)).collect::<Vec<_>>(),
        "seen": v.seen.iter().map(|n| name_or_someone(n)).collect::<Vec<_>>(),
        "local_ack": v.local_ack.map(|a| match a {
            LocalAck::Seen => "seen",
            LocalAck::Responding => "responding",
        }),
    })
}

pub fn diagnostics(core: &Core, audit_failures: u64) -> Value {
    let drops: serde_json::Map<String, Value> = core
        .diagnostics()
        .iter()
        .map(|(k, v)| (format!("{k:?}"), json!(v)))
        .collect();
    json!({"dropped": drops, "audit_write_failures": audit_failures})
}

/// A UI event as JSON for the desktop webview: `{"type": ..., ...}`.
pub fn ui_event(e: &UiEvent) -> Value {
    match e {
        UiEvent::AlarmShown { alarm: a, resumed } => {
            json!({"type": "alarm_shown", "alarm": alarm(a), "resumed": resumed})
        }
        UiEvent::AlarmUpdated(a) => json!({"type": "alarm_updated", "alarm": alarm(a)}),
        UiEvent::AlarmClosed(a) => json!({"type": "alarm_closed", "alarm": alarm(a)}),
        UiEvent::AlarmHistory(a) => json!({"type": "alarm_history", "alarm": alarm(a)}),
        UiEvent::SenderPanel { alarm: a, phase } => json!({
            "type": "sender_panel",
            "alarm": alarm(a),
            "phase": match phase {
                SenderPhase::Requested => "requested",
                SenderPhase::Delivered => "delivered",
                SenderPhase::NotYetDelivered => "not_yet_delivered",
                SenderPhase::CouldNotReach => "could_not_reach",
            },
        }),
        UiEvent::DrillToast { alarm_id, audible } => {
            json!({"type": "drill_toast", "alarm_id": alarm_id.to_hex(), "audible": audible})
        }
        UiEvent::StatusChanged(st) => json!({
            "type": "status",
            "level": level(st.level),
            "summary": st.summary(),
            "reasons": st.reasons.iter().map(|r| r.text()).collect::<Vec<_>>(),
            "direct": st.direct,
            "via_relay": st.via_relay,
        }),
        UiEvent::RoomChanged(room) => json!({"type": "room_changed", "room": room}),
        UiEvent::HoldProgress { fraction_permille } => {
            json!({"type": "hold_progress", "fraction": f64::from(*fraction_permille) / 1000.0})
        }
        UiEvent::HoldEnded => json!({"type": "hold_ended"}),
        UiEvent::PracticeComplete => json!({"type": "practice_complete"}),
        UiEvent::NearMiss { duration_ms, .. } => {
            json!({"type": "near_miss", "duration_ms": duration_ms})
        }
        UiEvent::JoinRequested {
            device,
            label,
            code,
        } => json!({
            "type": "join_requested",
            "device": device.to_hex(),
            "label": label,
            "code": code,
        }),
        UiEvent::JoinCode(c) => json!({"type": "join_code", "code": c}),
        UiEvent::JoinApproved { practice_name } => {
            json!({"type": "join_approved", "practice": practice_name})
        }
        UiEvent::Enrolled { practice_name } => {
            json!({"type": "enrolled", "practice": practice_name})
        }
        UiEvent::DrillReport(r) => json!({
            "type": "drill_report",
            "alarm_id": r.alarm_id.to_hex(),
            "rows": r.rows.len(),
        }),
        UiEvent::FewAdmins(n) => json!({"type": "few_admins", "admins": n}),
    }
}

fn role(r: Role) -> &'static str {
    match r {
        Role::Member => "member",
        Role::Admin => "admin",
        Role::Enroller => "enroller",
        Role::Other(_) => "unknown",
    }
}

/// The version this computer runs, as its heartbeats report it.
const OWN_VERSION: &str = env!("CARGO_PKG_VERSION");

/// Every device with a valid cert (members and admins), whether or not it
/// has been heard, with what is known of it.
pub fn devices(core: &Core, now: Mono, wall: u64) -> Value {
    let Some(t) = core.trust() else {
        return Value::Array(vec![]);
    };
    let me = core.device_id();
    let mut out = Vec::new();
    for d in t.members(wall) {
        let certs = t.valid_certs(&d, wall);
        let latest = |role| {
            certs
                .iter()
                .copied()
                .filter(|c| c.role == role)
                .max_by_key(|c| c.issued_at)
        };
        let member = latest(Role::Member);
        let Some(best) = latest(Role::Admin).or(member) else {
            continue;
        };
        // Promotion grants a new role. The member certificate still
        // records how and when the computer joined (FR-ENR-007).
        let enrolment = member.unwrap_or(best);
        let peer = core.peers().get(&d);
        let hb = peer.and_then(|p| p.heartbeat.as_ref());
        // A change this admin made that the device has not confirmed yet
        // (it may be off, or have its room set by its IT configuration).
        let pending = core.pending_settings(&d);
        // This computer's version is always known, so versions are mixed
        // exactly when some other computer's differs from it (H14).
        let app_version = if d == me {
            Some(OWN_VERSION)
        } else {
            hb.and_then(reported_version)
        };
        out.push(json!({
            "device": d.to_hex(),
            "device_short": d.short(),
            "this_device": d == me,
            "label": hb.map(|h| h.label.clone()).unwrap_or_else(|| best.label.clone()),
            "room": hb.map(|h| h.room.clone()),
            "pending_label": pending.and_then(|s| s.label.clone()),
            "pending_room": pending.and_then(|s| s.room.clone()),
            "user": hb.map(|h| h.user_display.clone()),
            "role": role(best.role),
            "enrolled_at": enrolment.issued_at,
            "token_id": enrolment.token_id.map(|x| x.to_hex()),
            "path": peer.map(|p| class(p.class(now))),
            "last_heard_ms": peer.and_then(|p| p.last_heard()).map(|t| now.since(t)),
            "status": peer.and_then(|p| p.status()).map(level),
            "app_version": app_version,
            "version_differs": app_version.is_some_and(|v| v != OWN_VERSION),
        }));
    }
    Value::Array(out)
}

/// Enrolment tokens this practice knows of (their enroller certs), with the
/// devices each enrolled. This is history, including former members.
pub fn tokens(core: &Core, wall: u64) -> Value {
    let Some(t) = core.trust() else {
        return Value::Array(vec![]);
    };
    let certs: Vec<_> = t.certs().map(|(_, b)| b).collect();
    let mut out = Vec::new();
    for b in certs.iter().filter(|b| b.role == Role::Enroller) {
        let Some(id) = b.token_id else { continue };
        let enrolled: Vec<Value> = certs
            .iter()
            .filter(|c| c.role != Role::Enroller && c.token_id == Some(id))
            .map(|c| json!({"device": c.subject.to_hex(), "label": c.label, "enrolled_at": c.issued_at}))
            .collect();
        out.push(json!({
            "token_id": id.to_hex(),
            "label": b.label,
            "issued_at": b.issued_at,
            "expires_at": b.expires_at,
            "expired": b.expires_at != 0 && wall > b.expires_at,
            "revoked": t.is_device_revoked(&b.subject),
            "enrolled": enrolled,
        }));
    }
    Value::Array(out)
}

fn cue_name(c: crate::proto::CueMode) -> &'static str {
    match c {
        crate::proto::CueMode::Silent => "silent",
        crate::proto::CueMode::Soft => "soft",
        crate::proto::CueMode::AlarmRamp => "alarm_ramp",
        crate::proto::CueMode::Other(_) => "unknown",
    }
}

fn pattern_name(p: crate::proto::SoundPattern) -> &'static str {
    match p {
        crate::proto::SoundPattern::A => "A",
        crate::proto::SoundPattern::B => "B",
        crate::proto::SoundPattern::C => "C",
        crate::proto::SoundPattern::Other(_) => "unknown",
    }
}

fn drill_name(d: crate::proto::DrillMode) -> &'static str {
    match d {
        crate::proto::DrillMode::Silent => "silent",
        crate::proto::DrillMode::Audible => "audible",
        crate::proto::DrillMode::Other(_) => "unknown",
    }
}

/// Practice-wide settings (FR-ADM-003); unset fields are null.
pub fn practice_settings(s: &crate::proto::PracticeSettings, version: u64) -> Value {
    json!({
        "version": version,
        "hold_ms": s.hold_ms,
        "cue_mode": s.cue_mode.map(cue_name),
        "sound_pattern": s.sound_pattern.map(pattern_name),
        "override_mute": s.override_mute,
        "drill_mode": s.drill_mode.map(drill_name),
        "drill_schedule": s.drill_schedule,
        "drill_coordinator": s.drill_coordinator.map(|d| d.to_hex()),
        "opening_hours": s.opening_hours,
        "relay_urls": s.relay_urls,
        "seed_peers": s.seed_peers,
    })
}

/// Applies the fields present in `p` to `cur`. A field given as null
/// clears it (back to the default); an absent field is unchanged.
pub fn merge_practice_settings(
    mut cur: crate::proto::PracticeSettings,
    p: &Value,
) -> Result<crate::proto::PracticeSettings, String> {
    use crate::proto::{CueMode, DrillMode, SoundPattern};
    let Some(m) = p.as_object() else {
        return Err("settings must be an object".into());
    };
    for (k, v) in m {
        let s = v.as_str();
        match k.as_str() {
            "hold_ms" => {
                cur.hold_ms = match v.as_u64() {
                    None if v.is_null() => None,
                    Some(h) if (1000..=3000).contains(&h) => Some(h as u32),
                    _ => return Err("hold_ms must be 1000 to 3000".into()),
                }
            }
            "cue_mode" => {
                cur.cue_mode = match s {
                    None if v.is_null() => None,
                    Some("silent") => Some(CueMode::Silent),
                    Some("soft") => Some(CueMode::Soft),
                    Some("alarm_ramp") => Some(CueMode::AlarmRamp),
                    _ => return Err("cue_mode must be silent, soft or alarm_ramp".into()),
                }
            }
            "sound_pattern" => {
                cur.sound_pattern = match s {
                    None if v.is_null() => None,
                    Some("A") => Some(SoundPattern::A),
                    Some("B") => Some(SoundPattern::B),
                    Some("C") => Some(SoundPattern::C),
                    _ => return Err("sound_pattern must be A, B or C".into()),
                }
            }
            "drill_mode" => {
                cur.drill_mode = match s {
                    None if v.is_null() => None,
                    Some("silent") => Some(DrillMode::Silent),
                    Some("audible") => Some(DrillMode::Audible),
                    _ => return Err("drill_mode must be silent or audible".into()),
                }
            }
            "override_mute" => {
                cur.override_mute = match v {
                    Value::Null => None,
                    Value::Bool(b) => Some(*b),
                    _ => return Err("override_mute must be true or false".into()),
                }
            }
            "opening_hours" | "drill_schedule" => {
                let t = match v {
                    Value::Null => None,
                    Value::String(t) if t.len() <= crate::proto::limits::CONFIG_STRING_MAX => {
                        Some(t.trim().to_owned()).filter(|t| !t.is_empty())
                    }
                    _ => return Err(format!("{k} must be text")),
                };
                if k == "drill_schedule"
                    && let Some(t) = &t
                {
                    crate::agent::schedule::parse(t)?;
                }
                if k == "opening_hours" {
                    cur.opening_hours = t;
                } else {
                    cur.drill_schedule = t;
                }
            }
            "relay_urls" | "seed_peers" => {
                let list = match v {
                    Value::Null => None,
                    Value::Array(a) => {
                        let mut out = Vec::new();
                        for x in a {
                            let x = x
                                .as_str()
                                .ok_or(format!("{k} must be a list of text"))?
                                .trim();
                            if k == "relay_urls"
                                && !(x.starts_with("wss://") || x.starts_with("ws://"))
                            {
                                return Err(format!("relay URL {x:?} must start with wss://"));
                            }
                            if !x.is_empty() {
                                out.push(x.to_owned());
                            }
                        }
                        if out.len() > 64 {
                            return Err(format!("{k}: at most 64"));
                        }
                        Some(out).filter(|o| !o.is_empty())
                    }
                    _ => return Err(format!("{k} must be a list")),
                };
                if k == "relay_urls" {
                    cur.relay_urls = list;
                } else {
                    cur.seed_peers = list;
                }
            }
            "drill_coordinator" => {
                cur.drill_coordinator = match s {
                    None if v.is_null() => None,
                    Some(h) => Some(
                        crate::proto::DeviceId::from_hex(h)
                            .ok_or("drill_coordinator must be a device id")?,
                    ),
                    None => return Err("drill_coordinator must be a device id".into()),
                }
            }
            other => return Err(format!("unknown setting {other}")),
        }
    }
    Ok(cur)
}

fn csv_field(s: &str) -> String {
    // Quote always; neutralise spreadsheet formulas.
    let s = if s.starts_with(['=', '+', '-', '@']) {
        format!("'{s}")
    } else {
        s.to_owned()
    };
    format!("\"{}\"", s.replace('"', "\"\""))
}

/// Audit entries as CSV: time (UTC, RFC 3339), kind, detail.
pub fn audit_csv(rows: &[(u64, String, String)]) -> String {
    let mut out = String::from("time_utc,kind,detail\n");
    for (at, kind, detail) in rows {
        out.push_str(&format!(
            "{},{},{}\n",
            rfc3339(*at),
            csv_field(kind),
            csv_field(detail)
        ));
    }
    out
}

/// Milliseconds since the epoch as `YYYY-MM-DDTHH:MM:SSZ`.
fn rfc3339(ms: u64) -> String {
    let secs = ms / 1000;
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    #[test]
    fn audit_csv_quotes_and_dates() {
        assert_eq!(super::rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(super::rfc3339(1_763_100_000_000), "2025-11-14T06:00:00Z");
        let csv = super::audit_csv(&[(0, "Kind".into(), "=cmd \"x\"".into())]);
        assert_eq!(
            csv,
            "time_utc,kind,detail\n1970-01-01T00:00:00Z,\"Kind\",\"'=cmd \"\"x\"\"\"\n"
        );
    }

    use super::*;

    #[test]
    fn settings_merge_and_validate() {
        let s = merge_practice_settings(
            Default::default(),
            &json!({"hold_ms": 2000, "cue_mode": "silent", "relay_urls": ["wss://r.example/v1/ws"]}),
        )
        .expect("valid");
        assert_eq!(s.hold_ms, Some(2000));
        assert_eq!(
            s.relay_urls.as_deref(),
            Some(&["wss://r.example/v1/ws".to_owned()][..])
        );
        let s = merge_practice_settings(s, &json!({"hold_ms": null})).expect("clear");
        assert_eq!(s.hold_ms, None);
        assert_eq!(s.cue_mode, Some(crate::proto::CueMode::Silent), "untouched");
        assert!(merge_practice_settings(s.clone(), &json!({"hold_ms": 50})).is_err());
        assert!(merge_practice_settings(s.clone(), &json!({"relay_urls": ["http://x"]})).is_err());
        assert!(merge_practice_settings(s.clone(), &json!({"drill_schedule": "Someday"})).is_err());
        assert!(
            merge_practice_settings(s.clone(), &json!({"drill_schedule": "Tue 07:45"})).is_ok()
        );
        assert!(merge_practice_settings(s, &json!({"colour": "red"})).is_err());
        let v = practice_settings(&Default::default(), 0);
        assert!(v["hold_ms"].is_null());
    }

    use crate::core::io::UserAction;
    use crate::core::time::DAY;
    use crate::core::{Identity, Input};
    use crate::crypto::DeviceKeys;
    use crate::proto::TokenId;

    const T0: u64 = 1_763_100_000_000;
    const JOINED: u64 = T0 + DAY;
    const ROLLOUT: TokenId = TokenId([1; 16]);

    type Code<'a> = (TokenId, &'a str, &'a [(&'a DeviceKeys, &'a str)]);

    fn practice_with_codes(codes: &[Code<'_>]) -> Core {
        use crate::core::bootstrap::{new_device_keys, new_practice};
        use crate::core::rng::CoreRng;
        use crate::crypto::token::{TokenRequest, create_token, enrol_with_token};
        use crate::proto::{Cbor, CertSerial};

        let mut rng = CoreRng::from_seed([18; 32]);
        let admin = new_device_keys(&mut rng);
        let mut state = new_practice(&mut rng, &admin, "Test Surgery", "Reception", T0).state;
        let practice = state.practice.as_ref().expect("practice");
        let issuer_chain = state.certs.clone();

        for &(token_id, token_label, computers) in codes {
            let (token, enroller_cert) = create_token(
                &admin,
                rng.bytes(),
                &state.group_keys[0].key,
                TokenRequest {
                    practice_id: practice.practice_id,
                    practice_name: practice.name.clone(),
                    root_pub: practice.root_pub,
                    label: token_label.into(),
                    token_id,
                    enroller_serial: CertSerial(rng.bytes()),
                    issued_at: T0,
                    expires_at: T0 + 30 * DAY,
                    epoch: 0,
                    relay_urls: vec![],
                    seed_peers: vec![],
                    network: Default::default(),
                    issuer_chain: issuer_chain.clone(),
                },
            )
            .expect("token");
            state.certs.push(enroller_cert.to_cbor());
            for (keys, label) in computers {
                let cert = enrol_with_token(&token, keys, label, CertSerial(rng.bytes()), JOINED)
                    .expect("enrol");
                state.certs.push(cert.to_cbor());
            }
        }

        let mut core = Core::new(
            Identity { keys: admin },
            state,
            Default::default(),
            [19; 32],
        );
        core.handle(Mono::ZERO, JOINED, Input::Tick);
        core
    }

    fn row<'a>(rows: &'a Value, field: &str, id: &str) -> &'a Value {
        rows.as_array()
            .expect("list")
            .iter()
            .find(|r| r[field] == id)
            .unwrap_or_else(|| panic!("missing {field} {id}"))
    }

    /// SE-18, FR-ENR-007: check both lists after promotion and code expiry.
    #[test]
    fn devices_are_listed_by_the_token_that_enrolled_them() {
        use crate::core::bootstrap::new_device_keys;
        let mut rng = crate::core::rng::CoreRng::from_seed([20; 32]);
        let room1 = new_device_keys(&mut rng);
        let room2 = new_device_keys(&mut rng);
        let desk = new_device_keys(&mut rng);
        let codes: [Code; 3] = [
            (
                ROLLOUT,
                "IT rollout",
                &[(&room1, "Room 1"), (&room2, "Room 2")],
            ),
            (TokenId([2; 16]), "Branch", &[(&desk, "Branch desk")]),
            (TokenId([3; 16]), "Spare", &[]),
        ];
        let mut core = practice_with_codes(&codes);
        let now = Mono::ZERO;
        core.handle(
            now,
            JOINED + DAY,
            Input::User(UserAction::Promote {
                device: room1.device_id(),
            }),
        );

        // The admin certificate and code expiry must both leave the
        // original enrolment visible (ADR 0012).
        let wall = T0 + 32 * DAY;
        let devices = devices(&core, now, wall);
        let tokens = tokens(&core, wall);
        assert_eq!(devices.as_array().expect("devices").len(), 4);
        assert_eq!(tokens.as_array().expect("tokens").len(), codes.len());
        let founder = row(&devices, "device", &core.device_id().to_hex());
        assert_eq!(founder.get("token_id"), Some(&Value::Null));
        for (id, label, computers) in codes {
            let token = row(&tokens, "token_id", &id.to_hex());
            assert_eq!(token["label"], label);
            assert_eq!(token["expired"], true);
            let enrolled = &token["enrolled"];
            assert_eq!(
                enrolled.as_array().expect("enrolled").len(),
                computers.len()
            );
            for (keys, label) in computers {
                let device = keys.device_id().to_hex();
                let member = row(&devices, "device", &device);
                let role = if keys.device_id() == room1.device_id() {
                    "admin"
                } else {
                    "member"
                };
                assert_eq!(member["role"], role);
                assert_eq!(member["token_id"], id.to_hex());
                assert_eq!(member["enrolled_at"], JOINED);
                let entry = row(enrolled, "device", &device);
                assert_eq!(entry["label"], *label);
                assert_eq!(entry["enrolled_at"], JOINED);
            }
        }
    }

    fn heartbeat_from_version(app_version: &str) -> crate::proto::Heartbeat {
        crate::proto::Heartbeat {
            label: "Room".into(),
            room: "Room".into(),
            user_display: String::new(),
            app_version: app_version.into(),
            proto_version: crate::proto::limits::PROTO_VERSION,
            platform: crate::proto::Platform::Other(0),
            tcp_port: 47474,
            addrs: vec![],
            capabilities: 0,
            audio: Default::default(),
            session: crate::proto::SessionState::Active,
            status: StatusLevel::Green,
            cert_serial: Default::default(),
            epoch: 0,
            alarm_digest: [0; 16],
            state_digest: [0; 16],
            near_miss_24h: 0,
            uptime_s: 0,
        }
    }

    /// H14: the device list flags computers on another version, older or
    /// newer, and never guesses about one it has not heard.
    #[test]
    fn devices_on_another_version_are_flagged() {
        use crate::core::bootstrap::new_device_keys;
        let mut rng = crate::core::rng::CoreRng::from_seed([22; 32]);
        let [same, older, newer, unheard] = [(); 4].map(|()| new_device_keys(&mut rng));
        let mut core = practice_with_codes(&[(
            ROLLOUT,
            "IT rollout",
            &[
                (&same, "Same"),
                (&older, "Older"),
                (&newer, "Newer"),
                (&unheard, "Unheard"),
            ],
        )]);
        let check =
            |rows: &Value, id: crate::proto::DeviceId, version: Option<&str>, differs: bool| {
                let r = row(rows, "device", &id.to_hex());
                assert_eq!(r.get("app_version"), Some(&json!(version)));
                assert_eq!(r["version_differs"], differs);
            };

        for (keys, version) in [(&same, OWN_VERSION), (&older, "0.0.1"), (&newer, "999.0.0")] {
            core.peers.heard(
                keys.device_id(),
                crate::proto::PathKind::Broadcast,
                None,
                Mono::ZERO,
                JOINED,
            );
            core.peers
                .heartbeat(keys.device_id(), heartbeat_from_version(version));
        }
        let rows = devices(&core, Mono::ZERO, JOINED);
        check(&rows, core.device_id(), Some(OWN_VERSION), false);
        check(&rows, same.device_id(), Some(OWN_VERSION), false);
        check(&rows, older.device_id(), Some("0.0.1"), true);
        check(&rows, newer.device_id(), Some("999.0.0"), true);
        check(&rows, unheard.device_id(), None, false);

        // An update clears the flag. A blank report isn't evidence of a mismatch.
        core.peers
            .heartbeat(older.device_id(), heartbeat_from_version(OWN_VERSION));
        core.peers
            .heartbeat(unheard.device_id(), heartbeat_from_version("  "));
        let rows = devices(&core, Mono::ZERO, JOINED);
        check(&rows, older.device_id(), Some(OWN_VERSION), false);
        check(&rows, unheard.device_id(), None, false);
        check(&rows, newer.device_id(), Some("999.0.0"), true);

        // The device certificate outlives the cached heartbeat.
        let keep = crate::core::time::PEER_FORGET;
        core.peers.prune(JOINED + keep);
        let rows = devices(&core, Mono(keep), JOINED + keep);
        check(&rows, newer.device_id(), Some("999.0.0"), true);
        core.peers.prune(JOINED + keep + 1);
        let rows = devices(&core, Mono(keep + 1), JOINED + keep + 1);
        check(&rows, newer.device_id(), None, false);
        assert!(
            rows.as_array()
                .expect("devices")
                .iter()
                .all(|r| r["version_differs"] == false)
        );
    }

    /// H13, ADR 0012: a cascade revokes only the access the code granted.
    #[test]
    fn revoking_a_leaked_code_preserves_independent_admin_access() {
        use crate::core::bootstrap::new_device_keys;
        let mut rng = crate::core::rng::CoreRng::from_seed([21; 32]);
        let room1 = new_device_keys(&mut rng);
        let room2 = new_device_keys(&mut rng);
        let mut core = practice_with_codes(&[(
            ROLLOUT,
            "IT rollout",
            &[(&room1, "Room 1"), (&room2, "Room 2")],
        )]);
        let now = Mono::ZERO;
        let wall = JOINED + DAY;
        core.handle(
            now,
            wall,
            Input::User(UserAction::Promote {
                device: room1.device_id(),
            }),
        );
        let enroller = core
            .trust()
            .expect("practice")
            .certs()
            .map(|(_, c)| c)
            .find(|c| c.role == Role::Enroller && c.token_id == Some(ROLLOUT))
            .expect("rollout code")
            .subject;
        core.handle(
            now,
            wall,
            Input::User(UserAction::Revoke {
                device: enroller,
                cascade: true,
                reason: "Leaked code".into(),
            }),
        );
        let remaining = devices(&core, now, wall);
        let rows = remaining.as_array().expect("remaining devices");
        assert_eq!(rows.len(), 2);
        assert!(
            !rows
                .iter()
                .any(|d| d["device"] == room2.device_id().to_hex())
        );
        let promoted = row(&remaining, "device", &room1.device_id().to_hex());
        assert_eq!(promoted["role"], "admin");
        assert_eq!(promoted.get("token_id"), Some(&Value::Null));
        let history = tokens(&core, wall);
        let token = row(&history, "token_id", &ROLLOUT.to_hex());
        assert_eq!(token["revoked"], true);
        assert_eq!(token["enrolled"].as_array().expect("history").len(), 2);
    }
}
