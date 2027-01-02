# Hazard log (initial draft)

Format follows DCB0129. Ratings are **proposed** and must be reviewed by the manufacturer's Clinical Safety Officer. Whether DCB0129 formally applies to a staff panic alarm is debatable. It is used here because it is the recognised framework and makes local DCB0160 assessment by practices easier.

## Risk matrix

Likelihood: Very low (1), Low (2), Medium (3), High (4), Very high (5).
Consequence (severity): Minor (1), Significant (2), Considerable (3), Major (4), Catastrophic (5).

This draft uses the example clinical risk matrix in NHS Digital's [DCB0129 Implementation Guidance](https://digital.nhs.uk/data-and-information/information-standards/information-standards-and-data-collections-including-extractions/publications-and-notifications/standards-and-collections/dcb0129-clinical-risk-management-its-application-in-the-manufacture-of-health-it-systems) v3.2 (2 May 2018), Table 9. DCB0160 Implementation Guidance v4.2 has the same table. Read across the likelihood row to the consequence column. Residual ratings assume the listed controls work. The evidence below shows which controls still need testing or implementation.

| Likelihood | Minor (1) | Significant (2) | Considerable (3) | Major (4) | Catastrophic (5) |
|---|---|---|---|---|---|
| Very high (5) | 3 | 4 | 4 | 5 | 5 |
| High (4) | 2 | 3 | 3 | 4 | 5 |
| Medium (3) | 2 | 2 | 3 | 3 | 4 |
| Low (2) | 1 | 2 | 2 | 3 | 4 |
| Very low (1) | 1 | 1 | 2 | 2 | 3 |

What each level means, from Table 10 of the same guidance:

1. Acceptable, no further action required.
2. Acceptable where the cost of further reduction outweighs the benefits gained, or where further risk reduction is impractical.
3. Undesirable level of risk. Attempts should be made to reduce it; it is acceptable only when further risk reduction is impractical.
4. Mandatory elimination of hazards, or addition of control measures to reduce risk to an acceptable level.
5. Unacceptable level of risk.

On 2026-12-16 we replaced the previous risk labels (Very low to Very high) with the levels in Table 9. This corrected seven scores down by one level: the initial risk of H02, H05, H07, H09, H10 and H18, and the residual risk of H07. The likelihood and consequence ratings stayed the same.

## Hazards

| ID | Hazard | Causes | Effect | Init L / C / Risk | Controls (spec refs) | Residual L / C / Risk |
|---|---|---|---|---|---|---|
| H01 | Alarm not delivered to anyone | Network blocks all paths; agent not running; device not enrolled | Person in danger gets no help | 3 / 5 / 4 | Multi-path delivery (ADR 0004); re-flood; relay; honest status light (FR-STS-003, P8); sender panel shows non-delivery (05, "Could not reach other devices"); watchdog (FR-PLT-002); drills (FR-DRL); coverage view | 1 / 5 / 3 |
| H02 | Alarm delivered but not noticed | Muted or missing speakers; user away; window hidden; locked screen | Delayed or no response | 3 / 4 / 3 | Audio status in receipt and heartbeat; amber status; override mute (FR-RCV-009); topmost window, taskbar flash; looping escalating sound; responder list visible to sender | 2 / 4 / 3 |
| H03 | Sender falsely reassured | UI shows delivery or responders when there are none | Sender stops seeking other help | 2 / 5 / 4 | Delivery count only from real receipts (P10); "Not yet delivered" at 5 s; explicit failure message at 15 s | 1 / 5 / 3 |
| H04 | Accidental alarm | Mis-click; object on keyboard; knee on button | Alarm fatigue; disruption; staff disable software | 4 / 2 / 3 | 1.5 s hold; soft cue during hold; cancel as sent in error; near-miss logging; lab test L10 | 2 / 2 / 2 |
| H05 | Malicious false alarm by outsider | Spoofed or replayed packets | Disruption; fatigue | 3 / 2 / 2 | Signatures, certs, encryption, persisted dedupe, max life (04; P2, P5) | 1 / 2 / 1 |
| H06 | Malicious false alarm by insider | Enrolled user abuses system | Disruption | 2 / 2 / 2 | Attribution and audit; admin revocation | 2 / 2 / 2 |
| H07 | Aggressor alerted by activation | Audible sound on sender device | Escalation of violence | 3 / 4 / 3 | Silent to room (ADR 0008); soft non-alarm cue only during hold; neutral sender panel | 1 / 4 / 2 |
| H08 | Stale alarm triggers response | Device wakes after incident; replay | Wasted response; fatigue | 3 / 1 / 2 | Anti-entropy sync, max life, expiry (FR-ALM-008; P5; S8) | 1 / 1 / 1 |
| H09 | Wrong location shown | Room misconfigured; hot-desking | Responders go to the wrong room | 3 / 4 / 3 | Room set at enrolment; room in tray menu; admin coverage shows rooms; optional confirm on login (post-v1); user display name shown | 2 / 4 / 3 |
| H10 | Remote session users unprotected | Citrix/RDS/thin clients | User believes they are covered | 3 / 4 / 3 | Remote session detection with visible disabled state (FR-PLT-003); documented limitation; IT guidance | 2 / 4 / 3 |
| H11 | Confusion with fire alarm | Similar sound pattern | Evacuation instead of help, or the reverse | 2 / 4 / 3 | Distinct rhythmic patterns (FR-RCV-011); choice of patterns; lab test L14; practice guidance | 1 / 4 / 2 |
| H12 | Loss of admin control | Sole admin leaves; keys lost | Cannot add or remove devices; revoked laptops stay enrolled | 3 / 3 / 3 | 2-admin warning (FR-ADM-004); recovery kit (04, flow D); non-cascade revocation | 1 / 3 / 2 |
| H13 | Lost or stolen device keeps access | Laptop theft | Read or inject alarms | 2 / 2 / 2 | Revocation and rotation; relay enforcement; DPAPI | 1 / 2 / 1 |
| H14 | Update breaks interoperability | Mixed versions in a practice | Partial delivery | 2 / 5 / 4 | Versioning rules (03); N-1 compatibility (NFR-COMP-001); mixed-version warning in admin view; managed updates | 1 / 5 / 3 |
| H15 | Reliance on Panic Button instead of emergency services | Users or practices treat it as a monitored alarm or a 999 route | Delayed emergency response | 3 / 5 / 4 | Clear documentation and first-run text that Panic Button calls colleagues nearby only; practice emergency procedures remain primary | 2 / 5 / 4 (open) |
| H16 | Lone person (home profile) with no responder | Nobody else present or enrolled | No help arrives | 3 / 5 / 4 | Home profile out of v1 scope; when introduced, require at least one other device and display "This only alerts people on your devices"; integration outputs to remote contacts (1.1) | n/a in v1 |
| H17 | Drill fatigue or alarm mistaken for drill | Too many or audible drills; drill flag misread | Real alarm ignored | 2 / 4 / 3 | Silent drills by default; drills visually distinct; real alarms never use drill styling (P12) | 1 / 4 / 2 |
| H18 | Agent prevents clinical work | Alert window steals focus or keystrokes into the clinical system | Data entry error in patient record | 2 / 3 / 2 | No default button; non-activating window (FR-RCV-002, FR-RCV-008); future HID uses vendor-defined interface, not keystrokes | 1 / 3 / 2 |

## Evidence for the controls

Recorded 2026-12-11 against the code on `main` (R45). For each hazard: the controls that are built and what shows they work, then the controls that are not built or not yet shown. The likelihood and consequence ratings above are unchanged: re-rating is for the CSO.

Where the evidence is:

- Simulator properties P1 to P12 and scenarios S1 to S17 (`spec/07-testing.md`) run in `crates/panic-button-sim/tests/`. CI runs the properties at 8 cases on every push; `s/check-deep --long` runs 1,000 cases, last passed 2026-11-22.
- `spec/rule-coverage.md` maps every rule in `spec/03-protocol.md` and `spec/04-security.md` to its tests.
- The GUI run-through (`s/gui-test`, 52 checks) drives three copies of the real app through their windows. The X11 test (`s/x11-test`) checks the button, the shortcut and status on a real X server. Both run on Linux only.
- The Windows smoke test (`tests/windows/msi-smoke.ps1`, 28 checks) installs the MSI on a Windows runner on every installer or desktop change.
- The hardware lab protocol L1 to L14 (`spec/07-testing.md`) has **not been run** (R44). Nor has a run-through on macOS, or on Windows beyond the smoke test (R33).

### H01 Alarm not delivered to anyone

- Relay TLS: if the provider cannot support the default TLS versions, the agent logs the error and skips relay connections. LAN delivery stays available. `relay_tls_supports_the_default_protocol_versions` checks compatibility when we update rustls.
- Multi-path delivery and re-flooding: P1 (delivery within 2, 5 or 8 s whenever a path exists) over random networks; S1 to S6 (multicast blocked, unicast only, VLANs bridged, relay, Wi-Fi isolation); `tests/netns/run.sh` with real binaries and real sockets.
- A late starter could miss a neighbour's address if the neighbour restarted after group traffic stopped. An early heartbeat shares the address while the path is available. `discovery_survives_a_restart_after_group_traffic_stops` checks multicast and broadcast separately, then delivery by unicast within 2 s. The four-device P9 regression also checks delivery across a bridge (ADR 0013, decision 22).
- Discovery and retries (2026-12-20): in the Linux `mdns` network test, two computers found each other and delivered an alarm with multicast and broadcast heartbeats blocked. A third with mDNS off stayed red. `tcp_retries_only_for_missing_receipts` checks the 2 s and 10 s retries separately for each peer.
- Busy TCP port (PR-38, PR-76): the Linux tests `tcp_fallback` and `tcp_fallback_token` reproduced a missing join approval and a missed alarm respectively. With the bound TCP port in join requests and heartbeats, the large approval arrived. Both tests delivered alarms in both directions within 3 s and confirmed a receipt on the fallback port with UDP blocked. A firewall may still block that port.
- Honest status: P8 (green only if an alarm would be delivered; red within 46 s of losing every path); S7; `core/status.rs` tests of every red and amber reason.
- Agent running: watchdog task (Windows smoke test: registered, ignores a start while running) and systemd timer (Linux; install and removal checked in Ubuntu and Fedora containers). Quit asks first, says this computer will not get alarms, and lasts only until the next sign-in; IT can remove it (`ui.allow_quit = false`); colleagues see the computer as not connected. Test: `the_watchdog_respects_a_quit_until_a_normal_start`.
- Multicast on the practice network: interfaces are joined practice network first, because a socket may join only 20 groups on Linux (fixed 2026-12-10; before, a computer with many container bridges could miss multicast on its Wi-Fi).
- Drills and their reports: `a_test_alarm_resolves_itself_after_a_minute`; `coordinator_runs_and_admins_record_skips`; GUI run-through (report "2 of 2 computers").
- Not yet shown: L1 to L8 in the lab; the macOS LaunchAgent watchdog (not built, R41); the status of a computer whose sockets close while another user's session is active (not built; only one Windows account can run Panic Button today).

### H02 Alarm delivered but not noticed

- Built: audio status in heartbeat and receipt; amber for muted or missing output (`amber_reasons`, `mute_override_clears_amber`, S17; X11 test "muted sound is reported"); override mute on Windows (`platform::windows_audio`; not available on Linux or macOS, where the status says so); alert window on top, on every workspace, with taskbar flash (`windows.rs`); looping, escalating sound (`alarm_loops_and_ramps_up`); coming list on the sender's panel (GUI run-through).
- Not yet shown: override mute on real Windows hardware, macOS audio, a listening check of the sounds (R31), L6. On Wayland the button may sit behind other windows; the Status tab says so.

### H03 Sender falsely reassured

- Built: delivery count from distinct receipts only (P10, `p10_delivered_counts_distinct_receipt_senders_not_origin`); "Not yet delivered" at 5 s and "Could not reach other devices" at 15 s (S7 checks both phases); the panel in the GUI run-through shows "Delivered to 2 devices" only after both receipts.
- Not yet shown: L4 in the lab.

### H04 Accidental alarm

- Built: hold time (`fr_act_002_triggers_at_hold_ms`, `late_release_after_hold_ms_still_triggers`); near-miss logging (`fr_act_009_near_miss_boundaries`); a short shortcut press raises nothing (X11 test, with key repeat on); cancel as sent in error, origin only (P11, `p11_only_origin_cancels`).
- Not yet shown: L10 (accidental press test with 10 people).

### H05 Malicious false alarm by an outsider

- Built: P2 and P11 under attack (garbage, bit flips, replays, cross-practice traffic, forgeries by a non-member holding the group key); S10, S11; fuzzing of every decoder (six targets, 10 minutes each, clean 2026-11-22 and 24); 200 datagrams a second per source before decryption (`at_most_200_datagrams_a_second_from_one_source`, built 2026-11-21).
- Not yet shown: an external security review.

### H06 Malicious false alarm by an insider

- Built: every message signed by its device; audit log on every device with CSV export; a member's practice settings and revocations are ignored (`a_members_practice_settings_and_revocations_are_ignored`); removal from the Admin tab (GUI run-through).
- The [SE-05 simulator tests](../spec/rule-coverage.md#threat-controls) check the device IDs in audit events for received alarms, responses, settings changes and removals. They also check enrolment by approval, promotion and admin recovery.
- An export from the acting computer can omit its own alarm responses and the practice settings it published. If no other computer received the change, there may be no audit entry anywhere. See [SE-05 audit gaps](../spec/rule-coverage.md#se-05-audit-gaps).

### H07 Aggressor alerted by activation

- Built: no alarm sound on the sending computer, only the optional soft cue while holding (`cue_is_quiet_and_ends_with_the_hold`; ADR 0008); neutral sender panel.
- Not yet shown: L11 (deliberate press under distraction).

### H08 Stale alarm triggers a response

- Built: P5; S8 (asleep through an alarm: history only), S9 (woken during an open alarm); expiry and clock skew (`fr_alm_008_expiry_and_skew`, P9 with clocks up to 10 minutes out).
- Not yet shown: L7.

### H09 Wrong location shown

- Built: room asked at first run (GUI run-through); room in Settings; rooms in the admin's device list, with changes shown as "Changing to" until the computer confirms; the person's name in the alert (or, with `user_display_source = room_only`, the computer's name).
- Built (2027-01-01): the tray menu shows this computer's room, or "not set", and follows changes by the person or an admin. `h09_room_changes_are_announced_on_the_device` checks the change event. `h09_the_tray_shows_the_room` checks the text.
- Updated (2027-01-02): the tray reads the effective room and editing permission together, separately from alarm notifications. `h09_only_members_can_edit_an_unlocked_room_from_the_tray` checks membership, removal and the IT lock. Settings follows changes while preserving an unsaved edit unless editing is no longer allowed.
- Manual check (2027-01-01): in the Linux app, the menu exported over D-Bus showed a room with `&` and `_` correctly after a change, and was disabled when configuration set the room.
- Manual check (2027-01-02): on a private Linux session bus, the tray followed edits and clearing the room, displayed an embedded NUL as a space and opened the hidden window. The room was disabled before enrolment and when set by IT. The GUI run-through checks the Settings field after removal.
- Not yet shown: the tray menu on a real Linux, Windows or macOS desktop (R33).
- Not built: confirming the room at sign-in (post-v1).

### H10 Remote session users unprotected

- Built: remote sessions detected and shown red on Windows (`SM_REMOTESESSION`) and Linux (logind, xrdp; X11 test "remote session is reported"); fast user switching pauses Panic Button with a red status (`inactive_session_takes_no_part_until_active_again`); IT guide says thin clients are not supported.
- Not yet shown: any of this on real Windows or macOS (R33). macOS has no remote-session detection (Screen Sharing shares the screen's own session).

### H11 Confusion with a fire alarm

- Built: three distinct rhythmic patterns (`patterns_differ`), chosen per practice.
- Not yet shown: L14 (side by side with the building's fire alarm test).

### H12 Loss of admin control

- [SE-32](../spec/rule-coverage.md) checks that a member can recover admin access with the practice kit, retain it after reloading the database and be recognised by a peer. The tests also check refusal of a wrong passphrase and a kit from a different practice.
- [SE-25](../spec/rule-coverage.md) checks that setup and replacement reject a wrong passphrase, practice ID or root key. The agent reads back the file before relying on it. A failed save during setup leaves the device unenrolled. A failed replacement leaves the old kit untouched. If verification fails after writing, retry with a new filename. This check cannot detect later damage or loss.
- Built: warning when there is one admin (GUI run-through); promote a second admin (`promote_member_to_admin`, GUI run-through); recovery kit (`round_trip`, `wrong_passphrase_fails`, `a_recovered_admin_cert_makes_a_member_an_admin`); the root key kept on no computer (`the_root_key_is_not_kept_after_setup`); passphrase strength meter (built 2026-12-10).
- Not built: recovery on a computer outside the practice (Q9); the printable kit page (SE-23).

### H13 Lost or stolen device keeps access

- Built: revocation and key rotation (P6, S14, S16); the relay drops revoked devices (`admin_revocation_closes_and_refuses_the_device`); keys encrypted with DPAPI on Windows (store tests on the Windows runner); cascading revocation for a compromised admin computer or a leaked code.
- A promoted computer keeps independent admin access when its code is revoked as leaked. The confirmation warns admins to remove unknown computers separately. The [SE-17 and SE-18 tests](../spec/rule-coverage.md) check this distinction and the code shown after promotion.
- Not built: keychain and Secret Service storage on macOS and Linux (the database file is owner-only).

### H14 Update breaks interoperability

- Built: unknown message types dropped, unknown keys ignored, other envelope versions dropped and counted (`rule-coverage.md` PR-20, PR-66, PR-67); golden vectors for every message type.
- Built (2026-12-31): the admin's device list warns when a computer last reported a different version from the admin's own. "Needs attention" includes these computers even when connected. Missing, blank or forgotten reports are marked unknown and cannot establish compatibility. `devices_on_another_version_are_flagged` checks the comparison, updates and expiry. `tests/gui/runthrough.py` checks the matching case on three computers.
- Manual check (2026-12-31): in isolated Linux network namespaces, the admin agent from #43 (0.2.1) flagged a peer built from tag `v0.2.0`. Both received an alarm from the other. The flag cleared after upgrading the peer in place. Both builds used protocol version 1.
- Not built: a delivery test between protocol versions N-1 and N (NFR-COMP-001).

### H15 Reliance on Panic Button instead of emergency services

- Built: the staff guide, the docs home page and first run say it does not call 999 or anyone outside the practice (first run since 2026-12-11).
- Not yet shown: the pilot review of the wording.

### H16 Lone person with no responder

- A `home` configuration profile exists for home testing (it shows Quit in the tray), but there is no home product in v1. A computer with no other devices is amber, "No other devices found".
- Not built: the "This only alerts people on your devices" text; requiring a second device.

### H17 Drill fatigue, or an alarm mistaken for a drill

- Built: P12 (drills never alert); silent drills by default; drill notice styled apart from alerts (GUI run-through: "Test alarm received").
- Not yet shown: L12.

### H18 Agent prevents clinical work

- Built: alert, panel and button windows open without taking focus (`focused(false)` in `windows.rs`); no default button in the alert.
- Not yet shown: a check against a real clinical system on Windows (R33).

## Proposed for the CSO

Found since the initial draft; not yet rated:

- **H01, cause: a person quits Panic Button.** Quit moved into Settings, where any user can reach it, on 2026-11-21 (staff and developers needed a way to stop it). Controls as listed under H01. Consider whether the practice profile should hide it by default.
- **H01, cause: too many network interfaces for multicast.** Fixed 2026-12-10; listed in case other operating systems have lower limits.
- **H01, cause: keys unreadable after downgrading on Windows.** Since DPAPI (2026-11-21), v0.2.1 and older cannot read the keys and shows red. Downgrading needs the computer enrolled again (ADR 0017).
- **H13: a leaked enrolment code.** Anyone with it can add a computer until it expires. Controls: codes expire (7 days by default in the app, 30 on the command line; Q10), the code list shows who joined with each, and "Leaked" revokes access through the code. Remove unknown admin computers separately.

## Open actions

- CSO to confirm the matrix and the ratings, and rate the proposed causes above.
- H15 remains open. The proposed residual risk is level 4 even with the warning and documentation. Under Table 10 the team must eliminate the hazard or add controls to reduce the risk to an acceptable level. The CSO must review the evidence and reassess the residual risk.
- Run the hardware lab protocol (R44) and the run-throughs on Windows and macOS (R33), and add their results here.
- Review H15 wording with practice managers during the pilot.
