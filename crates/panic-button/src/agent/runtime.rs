// SPDX-FileCopyrightText: 2026 Open Health Technology Foundation contributors
// SPDX-License-Identifier: AGPL-3.0-or-later WITH LicenseRef-PanicButton-app-store-exception

//! The agent runtime: one task owns the [`Core`], feeds it inputs from the
//! network drivers, the control API and timers, and performs its outputs
//! (`spec/02-architecture.md`, Runtime).

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::core::bootstrap::{enrol_with_token_state, new_device_keys};
use crate::core::config::LocalConfig;
use crate::core::io::{AlarmView, AudioCmd, Input, Output, UiEvent, UserAction};
use crate::core::persist::PersistedState;
use crate::core::rng::CoreRng;
use crate::core::{Core, Identity, Mono};
use crate::net::{Net, NetConfig};
use crate::proto::{AudioStatus, DeviceId, MsgId, SessionState, Source, Token};
use crate::store::Store;
use serde_json::{Value, json};
use tokio::sync::{broadcast, mpsc};

use crate::agent::config::ConfigFile;
use crate::agent::control::{self, Request, RpcError};

#[derive(Debug, thiserror::Error)]
pub enum AgentError {
    #[error("store: {0}")]
    Store(#[from] crate::store::StoreError),
    #[error("network: {0}")]
    Net(#[from] crate::net::NetError),
    #[error("enrolment token: {0}")]
    Token(String),
    #[error("I/O: {0}")]
    Io(#[from] std::io::Error),
    #[error("random number generator unavailable")]
    Rng,
}

#[derive(Debug, Clone)]
pub struct AgentOptions {
    pub data_dir: PathBuf,
    pub control_socket: PathBuf,
    pub config: ConfigFile,
    /// Allow `raise` over the control API (test builds, headless, or policy
    /// `allow_cli_raise`).
    pub allow_raise: bool,
    /// `--label`. Otherwise the label in this device's cert, else the host
    /// name.
    pub label: Option<String>,
    /// No audio device or interactive session: report working audio and an
    /// active session once at start. The desktop app reports real values.
    pub headless: bool,
}

/// A running agent, for the process that embeds it (the desktop app, or
/// the headless binary).
#[derive(Debug, Clone)]
pub struct AgentHandle {
    requests: mpsc::Sender<Request>,
    inputs: mpsc::Sender<Input>,
    events: broadcast::Sender<UiEvent>,
    audio: broadcast::Sender<AudioCmd>,
    volume_override: broadcast::Sender<bool>,
}

impl AgentHandle {
    /// A control API call in-process (same methods as the socket).
    pub async fn call(&self, method: &str, params: Value) -> Result<Value, RpcError> {
        let (reply, rx) = tokio::sync::oneshot::channel();
        self.requests
            .send(Request {
                method: method.to_owned(),
                params,
                reply,
            })
            .await
            .map_err(|_| RpcError::refused("agent stopped"))?;
        rx.await
            .unwrap_or_else(|_| Err(RpcError::refused("agent stopped")))
    }

    /// Platform inputs: audio status, session state, user display name.
    pub async fn input(&self, i: Input) {
        let _ = self.inputs.send(i).await;
    }

    pub fn events(&self) -> broadcast::Receiver<UiEvent> {
        self.events.subscribe()
    }

    pub fn audio(&self) -> broadcast::Receiver<AudioCmd> {
        self.audio.subscribe()
    }

    /// True while an alarm should override the system mute and volume
    /// (`alarm.override_mute`, only when the platform reported that it can).
    pub fn volume_override(&self) -> broadcast::Receiver<bool> {
        self.volume_override.subscribe()
    }
}

pub fn host_name() -> String {
    std::env::var("HOSTNAME")
        .ok()
        .or_else(|| std::fs::read_to_string("/etc/hostname").ok())
        .map(|s| s.trim().to_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "panic-button-agent".into())
}

/// The label in this device's own cert, if enrolled.
fn cert_label(state: &PersistedState) -> Option<String> {
    let own = state.own_serial?;
    state
        .certs
        .iter()
        .filter_map(|raw| {
            <crate::proto::Cert as crate::proto::Cbor>::from_cbor(raw)
                .ok()?
                .body()
                .ok()
        })
        .find(|b| b.serial == own)
        .map(|b| b.label)
        .filter(|l| !l.is_empty())
}

/// The device label shown to others.
fn effective_label(opts: &AgentOptions, state: &PersistedState) -> String {
    opts.label
        .clone()
        .or_else(|| cert_label(state))
        .unwrap_or_else(host_name)
}

pub fn os_seed() -> Result<[u8; 32], AgentError> {
    let mut s = [0u8; 32];
    getrandom::fill(&mut s).map_err(|_| AgentError::Rng)?;
    Ok(s)
}

fn wall_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Opens the store, loads or creates the identity, and enrols with a token
/// if one is configured and the device is not yet enrolled.
pub fn prepare(opts: &AgentOptions) -> Result<(Store, Identity, PersistedState), AgentError> {
    std::fs::create_dir_all(&opts.data_dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&opts.data_dir, std::fs::Permissions::from_mode(0o700))?;
    }
    let mut store = Store::open(&opts.data_dir.join("panic-button.db"))?;
    let mut rng = CoreRng::from_seed(os_seed()?);
    let keys = match store.load_identity()? {
        Some(k) => k,
        None => {
            let k = new_device_keys(&mut rng);
            store.save_identity(&k)?;
            tracing::info!("created device identity {}", k.device_id());
            k
        }
    };
    let mut state = store.load()?;
    if state.practice.is_none() {
        let token_text = match (
            &opts.config.enrolment.token,
            &opts.config.enrolment.token_file,
        ) {
            (Some(t), _) => Some(t.clone()),
            (None, Some(path)) => match std::fs::read_to_string(path) {
                Ok(t) => Some(t),
                Err(e) => {
                    tracing::warn!("cannot read token file {}: {e}", path.display());
                    None
                }
            },
            (None, None) => None,
        };
        if let Some(text) = token_text {
            let token = Token::parse(&text).map_err(|e| AgentError::Token(e.to_string()))?;
            let label = opts.label.clone().unwrap_or_else(host_name);
            let enrolled = enrol_with_token_state(&mut rng, &keys, &token, &label, wall_now())
                .map_err(|e| AgentError::Token(e.to_string()))?;
            store.apply_all(enrolled.to_ops().iter())?;
            state = store.load()?;
            tracing::info!("enrolled in {} with token", token.practice_name);
            // Blank the token where we can (`spec/04-security.md`, flow B).
            if let Some(path) = &opts.config.enrolment.token_file
                && std::fs::write(path, b"").is_err()
            {
                tracing::info!(
                    "could not blank {}; it remains valid until it expires",
                    path.display()
                );
            }
        }
    }
    Ok((store, Identity { keys }, state))
}

struct Runtime {
    core: Core,
    store: Store,
    net: Net,
    relays: crate::net::relay::RelayClients,
    start: Instant,
    events: broadcast::Sender<UiEvent>,
    audio: broadcast::Sender<AudioCmd>,
    volume_override: broadcast::Sender<bool>,
    allow_raise: bool,
    audit_failures: u64,
    local: LocalConfig,
    /// The latest platform inputs (audio, session, user, interfaces), sent
    /// again to a core rebuilt by `enrol`.
    platform: Vec<Input>,
}

/// Startup and in-place enrolment use the same running TCP listener.
fn agent_core(
    identity: Identity,
    state: PersistedState,
    local: &LocalConfig,
    net: &Net,
) -> Result<Core, AgentError> {
    Ok(Core::new(identity, state, local.clone(), os_seed()?).with_tcp_port(net.tcp_port()))
}

impl Runtime {
    fn now(&self) -> Mono {
        Mono(self.start.elapsed().as_millis() as u64)
    }

    fn handle(&mut self, input: Input) {
        if matches!(
            input,
            Input::AudioStatus { .. }
                | Input::SessionState(_)
                | Input::UserDisplay(_)
                | Input::InterfacesChanged(_)
        ) {
            let kind = std::mem::discriminant(&input);
            self.platform.retain(|i| std::mem::discriminant(i) != kind);
            self.platform.push(input.clone());
        }
        let now = self.now();
        let outs = self.core.handle(now, wall_now(), input);
        for o in outs {
            self.output(o);
        }
        if self.core.needs_reseed()
            && let Ok(s) = os_seed()
        {
            self.core.reseed(s);
        }
        self.net.set_mdns_tag(self.core.practice_tag().map(|t| t.0));
    }

    fn output(&mut self, o: Output) {
        match &o {
            Output::SendDatagram { .. } | Output::SendStream { .. } => self.net.send(&o),
            Output::SendRelay { relay, bytes } => self.relays.send(*relay, bytes),
            Output::Persist(op) => {
                if let Err(e) = self.store.apply(op) {
                    tracing::error!("persist failed: {e}");
                }
            }
            Output::Ui(e) => {
                tracing::debug!("ui: {e:?}");
                if let UiEvent::DrillReport(r) = e
                    && let Err(err) = self.store.save_drill_report(r)
                {
                    tracing::error!("saving drill report: {err}");
                }
                let _ = self.events.send(e.clone());
            }
            Output::Audio(a) => {
                tracing::debug!("audio: {a:?}");
                let _ = self.audio.send(*a);
            }
            Output::SetSystemVolumeOverride(on) => {
                tracing::info!("volume override: {on}");
                let _ = self.volume_override.send(*on);
            }
            Output::Log(e) => {
                if self.store.audit(wall_now(), e).is_err() {
                    self.audit_failures += 1;
                }
            }
        }
    }

    fn control(&mut self, req: Request) {
        let r = self.dispatch(&req.method, &req.params);
        let _ = req.reply.send(r);
    }

    fn dispatch(&mut self, method: &str, p: &Value) -> Result<Value, RpcError> {
        let alarm = |p: &Value| -> Result<MsgId, RpcError> {
            p.get("alarm_id")
                .and_then(Value::as_str)
                .and_then(MsgId::from_hex)
                .ok_or_else(|| RpcError::invalid_params("alarm_id (32 hex characters) required"))
        };
        let device = |p: &Value| -> Result<DeviceId, RpcError> {
            p.get("device")
                .and_then(Value::as_str)
                .and_then(DeviceId::from_hex)
                .ok_or_else(|| RpcError::invalid_params("device (64 hex characters) required"))
        };
        let wall = wall_now();
        // A display string param: at most 64 bytes (`spec/03-protocol.md`).
        let text = |p: &Value, key: &str| -> Result<Option<String>, RpcError> {
            match p.get(key) {
                None | Some(Value::Null) => Ok(None),
                Some(Value::String(s)) if s.trim().len() <= 64 => Ok(Some(s.trim().to_owned())),
                Some(Value::String(_)) => Err(RpcError::invalid_params(format!(
                    "{key} is at most 64 bytes"
                ))),
                _ => Err(RpcError::invalid_params(format!("{key} must be text"))),
            }
        };
        let source = |p: &Value| -> Result<Source, RpcError> {
            match p.get("source").and_then(Value::as_str).unwrap_or("button") {
                "button" => Ok(Source::Button),
                "hotkey" => Ok(Source::Hotkey),
                s => Err(RpcError::invalid_params(format!("unknown source {s}"))),
            }
        };
        match method {
            "status" => Ok(crate::agent::views::status(&self.core, self.now(), wall)),
            "hold.start" => self.user(UserAction::HoldStart {
                source: source(p)?,
                practice: p.get("practice").and_then(Value::as_bool).unwrap_or(false),
            }),
            "hold.end" => self.user(UserAction::HoldEnd { source: source(p)? }),
            "config" => {
                let c = self.core.config();
                Ok(json!({
                    "label": c.label,
                    "room": c.room,
                    "hold_ms": c.hold_ms,
                    "cue_mode": format!("{:?}", c.cue_mode).to_lowercase(),
                    "sound_pattern": format!("{:?}", c.sound_pattern),
                    "volume_pct": c.volume_pct,
                    "relay_urls": c.relay_urls,
                    "label_locked": self.local.label_locked,
                    "room_locked": self.local.room_locked,
                }))
            }
            "audit.export" => {
                // This device's audit log as CSV (FR-LOG-001), oldest first.
                let rows = self
                    .store
                    .audit_entries()
                    .map_err(|e| RpcError::refused(e.to_string()))?;
                Ok(json!({ "csv": crate::agent::views::audit_csv(&rows), "entries": rows.len() }))
            }
            "practice.settings" => {
                let (s, version) = self.core.practice_settings();
                Ok(crate::agent::views::practice_settings(&s, version))
            }
            "practice.set_settings" => {
                let (cur, _) = self.core.practice_settings();
                let next = crate::agent::views::merge_practice_settings(cur, p)
                    .map_err(RpcError::invalid_params)?;
                let admin = {
                    let me = self.core.device_id();
                    self.core.trust().is_some_and(|t| t.is_admin(&me, wall))
                };
                if !admin {
                    return Err(RpcError::refused(
                        "only a Practice Admin can change practice settings",
                    ));
                }
                self.user(UserAction::PublishSettings(next))
            }
            "device.set_room" | "device.set_label" => {
                let (key, locked) = if method == "device.set_room" {
                    ("room", self.local.room_locked)
                } else {
                    ("label", self.local.label_locked)
                };
                let v = Some(
                    text(p, key)?
                        .ok_or_else(|| RpcError::invalid_params(format!("{key} required")))?,
                );
                if locked {
                    return Err(RpcError::refused(format!(
                        "the {key} is set by this computer's configuration"
                    )));
                }
                let (label, room) = if key == "room" { (None, v) } else { (v, None) };
                self.user(UserAction::SetOwnSettings { label, room })
            }
            "admin.device_settings" => {
                let d = device(p)?;
                let label = text(p, "label").ok().flatten();
                let room = text(p, "room").ok().flatten();
                if label.is_none() && room.is_none() {
                    return Err(RpcError::invalid_params("label or room required"));
                }
                self.user(UserAction::AssignDeviceSettings {
                    device: d,
                    label,
                    room,
                })
            }
            "peers" => Ok(crate::agent::views::peers(&self.core, self.now(), wall)),
            "alarms" => Ok(Value::Array(
                self.core
                    .alarm_views(wall)
                    .iter()
                    .map(crate::agent::views::alarm)
                    .collect(),
            )),
            "diagnostics" => Ok(crate::agent::views::diagnostics(&self.core, self.audit_failures)),
            "raise" => {
                if !self.allow_raise {
                    return Err(RpcError::refused(
                        "raising from the control API is disabled (policy allow_cli_raise)",
                    ));
                }
                self.handle(Input::User(UserAction::RaiseNow {
                    source: Source::Cli,
                }));
                let own = self
                    .core
                    .alarm_views(wall)
                    .into_iter()
                    .filter(|v| v.own && !v.drill)
                    .max_by_key(|v| v.raised_at);
                Ok(own.map(|v| crate::agent::views::alarm(&v)).unwrap_or(Value::Null))
            }
            "respond" => self.user(UserAction::Respond {
                alarm_id: alarm(p)?,
            }),
            "seen" => self.user(UserAction::Seen {
                alarm_id: alarm(p)?,
            }),
            "resolve" => self.user(UserAction::Resolve {
                alarm_id: alarm(p)?,
            }),
            "cancel" => self.user(UserAction::Cancel {
                alarm_id: alarm(p)?,
            }),
            "drill.run" => self.user(UserAction::RunDrill),
            "drill.reports" => {
                let rs = self
                    .store
                    .drill_reports()
                    .map_err(|e| RpcError::refused(e.to_string()))?;
                Ok(Value::Array(
                    rs.iter()
                        .map(|r| {
                            json!({
                                "alarm_id": r.alarm_id.to_hex(),
                                "started_at": r.started_at,
                                "received": r.received,
                                "expected": r.expected,
                                "skipped": r.skipped,
                            })
                        })
                        .collect(),
                ))
            }
            "drill.report" => {
                let id = alarm(p)?;
                let rs = self
                    .store
                    .drill_reports()
                    .map_err(|e| RpcError::refused(e.to_string()))?;
                let r = rs
                    .iter()
                    .find(|r| r.alarm_id == id)
                    .ok_or_else(|| RpcError::refused("no report for that drill on this device"))?;
                Ok(json!({
                    "alarm_id": r.alarm_id.to_hex(),
                    "started_at": r.started_at,
                    "received": r.received,
                    "expected": r.expected,
                    "csv": r.csv,
                }))
            }
            "devices" => Ok(crate::agent::views::devices(&self.core, self.now(), wall)),
            "tokens" => Ok(crate::agent::views::tokens(&self.core, wall)),
            "token.revoke" => {
                let id = p
                    .get("token_id")
                    .and_then(Value::as_str)
                    .and_then(crate::proto::TokenId::from_hex)
                    .ok_or_else(|| {
                        RpcError::invalid_params("token_id (32 hex characters) required")
                    })?;
                let enroller = self
                    .core
                    .trust()
                    .and_then(|t| {
                        t.certs()
                            .find(|(_, b)| {
                                b.role == crate::proto::Role::Enroller
                                    && b.token_id == Some(id)
                            })
                            .map(|(_, b)| b.subject)
                    })
                    .ok_or_else(|| RpcError::refused("no token with that id"))?;
                // Revoking the enroller stops new enrolments; devices it
                // already enrolled stay members (ADR 0012), unless the admin
                // says the token leaked (`spec/04-security.md`, Known
                // limitation).
                let cascade = p.get("cascade").and_then(Value::as_bool).unwrap_or(false);
                self.user(UserAction::Revoke {
                    device: enroller,
                    cascade,
                    reason: if cascade {
                        "Enrolment token leaked"
                    } else {
                        "Enrolment token revoked"
                    }
                    .into(),
                })
            }
            "admin.revoke" => self.user(UserAction::Revoke {
                device: device(p)?,
                cascade: p.get("cascade").and_then(Value::as_bool).unwrap_or(false),
                reason: p
                    .get("reason")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned(),
            }),
            "join.start" => {
                if self.core.is_enrolled() {
                    return Err(RpcError::refused("this computer is already in a practice"));
                }
                if self.core.joining().is_none() {
                    self.handle(Input::User(UserAction::StartJoin {
                        practice_hint: None,
                    }));
                }
                Ok(self.join_view())
            }
            "join.status" => Ok(self.join_view()),
            "enrol" => self.enrol(p.get("token").and_then(Value::as_str)),
            "admin.join_requests" => Ok(Value::Array(
                self.core
                    .pending_joins(self.now())
                    .into_iter()
                    .map(|(d, label, code)| json!({"device": d.to_hex(), "label": label, "code": code}))
                    .collect(),
            )),
            "join.confirm" => {
                if !matches!(self.core.joining(), Some((_, Some(_)))) {
                    return Err(RpcError::refused("no Practice Admin has approved this computer yet"));
                }
                self.handle(Input::User(UserAction::ConfirmJoin));
                Ok(self.join_view())
            }
            "join.cancel" => self.user(UserAction::CancelJoin),
            "admin.approve_join" => self.user(UserAction::ApproveJoin { device: device(p)? }),
            "admin.reject_join" => self.user(UserAction::RejectJoin { device: device(p)? }),
            "admin.promote" => self.user(UserAction::Promote { device: device(p)? }),
            _ => Err(RpcError::not_found(method)),
        }
    }

    /// Weekly drills: run one if this device is the coordinator and it is
    /// time; on admin devices, record a slot with no drill as skipped.
    fn check_schedule(&mut self) {
        use crate::agent::schedule::{Due, counts_for, due, last_slot, parse};
        let (s, _) = self.core.practice_settings();
        let (Some(text), Some(coord)) = (s.drill_schedule, s.drill_coordinator) else {
            return;
        };
        let w = match parse(&text) {
            Ok(w) => w,
            Err(e) => {
                tracing::debug!("drill schedule: {e}");
                return;
            }
        };
        let Some(slot) = last_slot(w, &jiff::ZonedDateTime::now()) else {
            return;
        };
        let wall = wall_now();
        // Only recent slots: an agent that was off for a week should not
        // backfill skips it cannot judge.
        if wall.saturating_sub(slot) > 24 * 60 * 60 * 1000 {
            return;
        }
        let me = self.core.device_id();
        let admin = self.core.trust().is_some_and(|t| t.is_admin(&me, wall));
        let reports = self.store.drill_reports().unwrap_or_default();
        let ran = self
            .core
            .alarm_views(wall)
            .iter()
            .any(|v| v.drill && v.origin == coord && counts_for(slot, v.raised_at))
            || reports
                .iter()
                .any(|r| !r.skipped && counts_for(slot, r.started_at) && coord == me);
        let recorded = reports.iter().any(|r| r.skipped && r.started_at == slot);
        match due(slot, wall, coord == me, admin, ran, recorded) {
            Due::Run(_) => {
                tracing::info!("running the scheduled drill ({text})");
                self.handle(Input::User(UserAction::RunDrill));
            }
            Due::Skipped(slot) => {
                tracing::warn!("the scheduled drill ({text}) did not run");
                if let Err(e) = self.store.save_skipped_drill(slot) {
                    tracing::error!("recording a skipped drill: {e}");
                }
            }
            Due::Nothing => {}
        }
    }

    /// Enrols a running agent that has no practice: with an enrolment
    /// token, or from a practice already written to the store (the desktop
    /// app's "Set up a new practice"). The core is rebuilt from the store;
    /// the network keeps running and platform inputs are sent again.
    fn enrol(&mut self, token: Option<&str>) -> Result<Value, RpcError> {
        if self.core.is_enrolled() {
            return Err(RpcError::refused("this computer is already in a practice"));
        }
        let err = |e: &dyn std::fmt::Display| RpcError::refused(e.to_string());
        let keys = self
            .store
            .load_identity()
            .map_err(|e| err(&e))?
            .ok_or_else(|| RpcError::refused("no device identity"))?;
        if let Some(text) = token {
            let token = Token::parse(text.trim()).map_err(|e| {
                RpcError::invalid_params(format!("not a valid enrolment code: {e}"))
            })?;
            let mut rng = CoreRng::from_seed(os_seed().map_err(|e| err(&e))?);
            let enrolled =
                enrol_with_token_state(&mut rng, &keys, &token, &self.local.label, wall_now())
                    .map_err(|e| err(&e))?;
            self.store
                .apply_all(enrolled.to_ops().iter())
                .map_err(|e| err(&e))?;
            tracing::info!("enrolled in {} with token", token.practice_name);
        }
        let state = self.store.load().map_err(|e| err(&e))?;
        if state.practice.is_none() {
            return Err(RpcError::refused("no practice to join"));
        }
        self.core =
            agent_core(Identity { keys }, state, &self.local, &self.net).map_err(|e| err(&e))?;
        tracing::info!("core restarted in practice");
        for i in self.platform.clone() {
            self.handle(i);
        }
        Ok(self.join_view())
    }

    /// Joining by approval: `{enrolled, practice, joining, code, approved}`.
    fn join_view(&self) -> Value {
        let j = self.core.joining();
        json!({
            "nearby": self.core.nearby(self.now()),
            "enrolled": self.core.is_enrolled(),
            "practice": self.core.practice().map(|p| p.name.clone()),
            "joining": j.is_some(),
            "code": j.as_ref().map(|(c, _)| c.clone()),
            "approved": j.and_then(|(_, a)| a),
        })
    }

    fn user(&mut self, a: UserAction) -> Result<Value, RpcError> {
        self.handle(Input::User(a));
        Ok(json!({"ok": true}))
    }
}

/// Waits for the next alert (`wait_alarm`), answered outside the core task.
async fn wait_alarm(
    mut rx: broadcast::Receiver<UiEvent>,
    timeout: Duration,
) -> Result<Value, RpcError> {
    let r = tokio::time::timeout(timeout, async move {
        loop {
            match rx.recv().await {
                Ok(UiEvent::AlarmShown { alarm, .. }) => return Ok(alarm),
                Ok(_) => {}
                Err(broadcast::error::RecvError::Lagged(_)) => {}
                Err(broadcast::error::RecvError::Closed) => return Err(()),
            }
        }
    })
    .await;
    match r {
        Ok(Ok(a)) => Ok(crate::agent::views::alarm(&a as &AlarmView)),
        Ok(Err(())) => Err(RpcError::refused("agent stopping")),
        Err(_) => Err(RpcError::refused("timed out waiting for an alarm")),
    }
}

/// Runs the agent until the process is stopped (Ctrl-C) or the agent
/// task ends.
pub async fn run(opts: AgentOptions) -> Result<(), AgentError> {
    let (handle, task) = start(opts).await?;
    let _keep = handle;
    tokio::select! {
        _ = task => Ok(()),
        _ = tokio::signal::ctrl_c() => {
            tracing::info!("stopping");
            Ok(())
        }
    }
}

/// Starts the agent on the current tokio runtime. Returns a handle and the
/// agent task; dropping every handle does not stop the agent.
pub async fn start(
    opts: AgentOptions,
) -> Result<(AgentHandle, tokio::task::JoinHandle<()>), AgentError> {
    let (store, identity, state) = prepare(&opts)?;
    let label = effective_label(&opts, &state);
    let local = opts.config.local_config(&label);
    let (in_tx, in_rx) = mpsc::channel::<Input>(4096);
    let net = Net::start(
        NetConfig {
            port: local.port,
            multicast_group: opts
                .config
                .network
                .multicast_group
                .unwrap_or_else(|| crate::proto::limits::DEFAULT_MCAST_GROUP.into()),
            multicast_ttl: u32::from(opts.config.network.multicast_ttl.unwrap_or(1)),
            mdns: opts.config.network.mdns.unwrap_or(true),
        },
        in_tx.clone(),
    )
    .await?;
    if net.tcp_port() != local.port {
        tracing::info!("advertising fallback TCP port {}", net.tcp_port());
    }
    let core = agent_core(identity, state, &local, &net)?;
    let (auth_tx, auth_rx) = mpsc::channel::<crate::net::relay::AuthRequest>(16);
    let relays = crate::net::relay::RelayClients::start(
        &opts.config.network.relay_urls,
        opts.config.network.relay_ca_pem.as_deref(),
        in_tx.clone(),
        auth_tx,
    );
    tracing::info!("device {} starting", core.device_id());
    let (events, _) = broadcast::channel(1024);
    let (audio, _) = broadcast::channel(64);
    let (volume_override, _) = broadcast::channel(16);
    let mut rt = Runtime {
        core,
        store,
        net,
        relays,
        start: Instant::now(),
        events: events.clone(),
        audio: audio.clone(),
        volume_override: volume_override.clone(),
        allow_raise: opts.allow_raise || opts.config.policy.allow_cli_raise.unwrap_or(false),
        audit_failures: 0,
        local,
        platform: Vec::new(),
    };
    if opts.headless {
        rt.handle(Input::AudioStatus {
            status: AudioStatus {
                output_present: true,
                muted: false,
                volume_pct: 100,
            },
            override_available: false,
        });
        rt.handle(Input::SessionState(SessionState::Active));
    }
    rt.handle(Input::UserDisplay(label));

    let (ctl_tx, ctl_rx) = mpsc::channel::<Request>(64);
    let path = opts.control_socket.clone();
    let socket_tx = ctl_tx.clone();
    tokio::spawn(async move {
        if let Err(e) = control::serve(&path, socket_tx).await {
            tracing::error!("control API: {e}");
        }
    });
    let handle = AgentHandle {
        requests: ctl_tx,
        inputs: in_tx,
        events,
        audio,
        volume_override,
    };
    // Drill reports are kept for 400 days (spec/02-architecture.md).
    let cutoff = wall_now().saturating_sub(400 * 24 * 60 * 60 * 1000);
    if let Err(e) = rt.store.prune_drill_reports(cutoff) {
        tracing::warn!("pruning drill reports: {e}");
    }
    let task = tokio::spawn(agent_loop(
        rt,
        handle.inputs.clone(),
        in_rx,
        ctl_rx,
        auth_rx,
    ));
    Ok((handle, task))
}

/// Admin recovery: opens the kit (slow, by design) and has the practice
/// root sign an admin cert for this device.
fn recovery_cert(
    kit_path: &std::path::Path,
    passphrase: &str,
    practice: crate::proto::PracticeId,
    me: DeviceId,
    kx: [u8; 32],
    label: String,
    wall: u64,
) -> Result<Vec<u8>, String> {
    use crate::proto::Cbor;
    let bytes =
        std::fs::read(kit_path).map_err(|e| format!("cannot read {}: {e}", kit_path.display()))?;
    let kit = crate::crypto::recovery::RecoveryKit::from_cbor(&bytes)
        .map_err(|_| "that file is not a Panic Button recovery kit".to_owned())?;
    let contents = crate::crypto::recovery::open_kit(&kit, passphrase)
        .map_err(|_| "the passphrase does not open this recovery kit".to_owned())?;
    if contents.practice_id != practice {
        return Err(format!(
            "this recovery kit is for {}, not this practice",
            contents.practice_name
        ));
    }
    let mut serial = [0u8; 16];
    getrandom::fill(&mut serial).map_err(|_| "no random numbers".to_owned())?;
    let cert = crate::crypto::cert::issue_cert(
        &contents.root,
        crate::proto::CertBody {
            version: crate::proto::cert::CERT_VERSION,
            practice_id: practice,
            serial: crate::proto::CertSerial(serial),
            subject: me,
            subject_kx: kx,
            role: crate::proto::Role::Admin,
            label,
            issued_at: wall,
            expires_at: 0,
            issuer: [0; 32],
            token_id: None,
        },
    );
    Ok(cert.to_cbor())
}

/// Starts admin recovery off the agent loop and answers when the new cert
/// has been handed to the core.
fn start_recovery(rt: &Runtime, req: Request, inputs: mpsc::Sender<Input>) {
    let wall = wall_now();
    let me = rt.core.device_id();
    let own = rt.core.trust().and_then(|t| {
        t.valid_certs(&me, wall)
            .into_iter()
            .max_by_key(|b| b.issued_at)
            .map(|b| (b.practice_id, b.subject_kx, b.label.clone()))
    });
    let kit = req
        .params
        .get("kit_path")
        .and_then(Value::as_str)
        .map(crate::agent::paths::expand_str);
    let pass = req
        .params
        .get("passphrase")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let (Some((practice, kx, label)), Some(kit), Some(pass)) = (own, kit, pass) else {
        let _ = req.reply.send(Err(RpcError::invalid_params(
            "kit_path and passphrase required, on a device enrolled in the practice",
        )));
        return;
    };
    tokio::spawn(async move {
        let r = tokio::task::spawn_blocking(move || {
            recovery_cert(&kit, &pass, practice, me, kx, label, wall)
        })
        .await
        .unwrap_or_else(|_| Err("recovery failed".into()));
        let reply = match r {
            Ok(raw) => {
                let _ = inputs
                    .send(Input::User(UserAction::InstallOwnCert(raw)))
                    .await;
                Ok(json!({"ok": true}))
            }
            Err(e) => Err(RpcError::refused(e)),
        };
        let _ = req.reply.send(reply);
    });
}

async fn agent_loop(
    mut rt: Runtime,
    inputs: mpsc::Sender<Input>,
    mut in_rx: mpsc::Receiver<Input>,
    mut ctl_rx: mpsc::Receiver<Request>,
    mut auth_rx: mpsc::Receiver<crate::net::relay::AuthRequest>,
) {
    let mut ifaces = tokio::time::interval(Duration::from_secs(5));
    let mut schedule = tokio::time::interval(Duration::from_secs(30));
    loop {
        let deadline = rt
            .core
            .next_deadline()
            .map(|d| rt.start + Duration::from_millis(d.0))
            .unwrap_or_else(|| Instant::now() + Duration::from_secs(1));
        tokio::select! {
            Some(input) = in_rx.recv() => rt.handle(input),
            Some(req) = ctl_rx.recv() => {
                if req.method == "wait_alarm" {
                    let ms = req.params.get("timeout_ms").and_then(Value::as_u64).unwrap_or(10_000);
                    let rx = rt.events.subscribe();
                    tokio::spawn(async move {
                        let r = wait_alarm(rx, Duration::from_millis(ms)).await;
                        let _ = req.reply.send(r);
                    });
                } else if req.method == "admin.recover" {
                    start_recovery(&rt, req, inputs.clone());
                } else {
                    rt.control(req);
                }
            }
            Some(a) = auth_rx.recv() => {
                let env = rt.core.relay_auth(a.nonce, a.resume_cursor, wall_now());
                let _ = a.reply.send(env);
            }
            _ = tokio::time::sleep_until(deadline.into()) => rt.handle(Input::Tick),
            _ = schedule.tick() => rt.check_schedule(),
            _ = ifaces.tick() => {
                if let Some(i) = rt.net.poll_interfaces() {
                    rt.handle(i);
                }
            }
        }
    }
}

#[cfg(test)]
mod recovery_tests {
    use super::*;
    use crate::agent::setup::{TokenOptions, create_enrolment_token, init_practice};
    use crate::proto::{Cbor, Cert, PracticeId, Role};
    use std::path::Path;

    const PASS: &str = "a long enough passphrase";

    /// SE-32, H12: flow D must refuse an unreadable kit or one issued for
    /// another practice, even with the correct passphrase.
    #[test]
    fn recovery_requires_a_readable_kit_for_this_practice() {
        let dir = tempfile::tempdir().expect("tempdir");
        let kit = dir.path().join("kit");
        let practice = init_practice(dir.path(), "Test Surgery", "Desk", PASS, &kit).expect("init");
        let id = PracticeId::from_hex(&practice.practice_id).expect("practice id");
        let keys = new_device_keys(&mut CoreRng::from_seed([3; 32]));
        let wall = wall_now();
        let refused = |path: &Path, pass: &str, practice_id, reason: &str| {
            let error = recovery_cert(
                path,
                pass,
                practice_id,
                keys.device_id(),
                keys.kx_pub(),
                "Room 1".into(),
                wall,
            )
            .expect_err(reason);
            assert!(error.contains(reason), "expected {reason:?}, got {error:?}");
        };
        refused(&kit, "the wrong passphrase", id, "does not open");
        refused(&kit, PASS, PracticeId([7; 16]), "is for Test Surgery");
        let junk = dir.path().join("junk");
        std::fs::write(&junk, b"not a kit").expect("write");
        refused(&junk, PASS, id, "not a Panic Button recovery kit");
        refused(&dir.path().join("missing"), PASS, id, "cannot read");
    }

    /// SE-32, FR-ADM-005, H12: the root signs an admin certificate for
    /// the enrolled member's own keys. Access must survive a restart.
    #[test]
    fn a_recovery_kit_makes_a_member_an_admin() {
        let dir = tempfile::tempdir().expect("tempdir");
        let admin_dir = dir.path().join("admin");
        let kit = dir.path().join("kit");
        init_practice(&admin_dir, "Test Surgery", "Reception", PASS, &kit).expect("init");
        let options = TokenOptions {
            days: 1,
            ..Default::default()
        };
        let code = create_enrolment_token(&admin_dir, &options).expect("token");
        let token = Token::parse(&code.text).expect("parse");

        let joined = wall_now();
        let wall = joined + crate::core::time::MINUTE;
        let mut rng = CoreRng::from_seed([1; 32]);
        let keys = new_device_keys(&mut rng);
        let (me, kx) = (keys.device_id(), keys.kx_pub());
        let state =
            enrol_with_token_state(&mut rng, &keys, &token, "Room 1", joined).expect("enrol");
        let db = dir.path().join("member.db");
        let mut store = Store::open(&db).expect("member store");
        store.save_identity(&keys).expect("save identity");
        store.apply_all(&state.to_ops()).expect("save enrolment");
        let mut core = Core::new(Identity { keys }, state, Default::default(), [2; 32]);
        core.handle(Mono::ZERO, wall, Input::Tick);
        let role = |c: &Core| c.trust().expect("trust").role(&me, wall);
        assert_eq!(role(&core), Some(Role::Member));

        let practice = core.practice().expect("practice");
        let raw = recovery_cert(
            &kit,
            PASS,
            practice.practice_id,
            me,
            kx,
            "Room 1".into(),
            wall,
        )
        .expect("recover");
        let cert = Cert::from_cbor(&raw).expect("decode");
        let body = crate::crypto::cert::verify_cert_signature(&cert).expect("signature");
        assert_eq!(body.issuer, practice.root_pub, "signed by the root");
        assert_eq!(body.practice_id, practice.practice_id);
        assert_eq!((body.subject, body.subject_kx), (me, kx));
        assert_eq!(body.role, Role::Admin);
        assert_eq!(body.label, "Room 1");
        assert_eq!(body.issued_at, wall);
        assert_eq!(
            body.token_id, None,
            "a root-issued certificate has no token"
        );
        assert_eq!(body.expires_at, 0, "admin access does not expire");

        let outputs = core.handle(
            Mono::ZERO,
            wall,
            Input::User(UserAction::InstallOwnCert(raw)),
        );
        assert_eq!(role(&core), Some(Role::Admin));
        for output in outputs {
            if let Output::Persist(op) = output {
                store.apply(&op).expect("persist recovery");
            }
        }
        drop(core);
        drop(store);

        let store = Store::open(&db).expect("reopen member store");
        let keys = store.load_identity().expect("load identity").expect("keys");
        let state = store.load().expect("load membership");
        let mut restarted = Core::new(Identity { keys }, state, Default::default(), rng.bytes());
        restarted.handle(Mono::ZERO, wall, Input::Tick);
        assert_eq!(restarted.device_id(), me);
        assert_eq!(role(&restarted), Some(Role::Admin));
    }
}
