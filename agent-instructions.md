# Agent instructions

Panic Button is an open-source, LAN-first staff panic alarm for GP practices, stewarded by OHTF. It is not a monitored alarm, not a 999 route and never handles patient data. People's safety depends on this software working. When in doubt, favour (a) delivering the alarm and (b) honestly reporting when it might not be delivered.

This file is the entry point for AI coding agents (`AGENTS.md` and `CLAUDE.md` point here). Read it before changing anything.

## Read first

1. [README.md](README.md).
2. [spec/README.md](spec/README.md), then `spec/00` to `spec/09` in order, then [spec/adr/](spec/adr/).
3. [SAFETY.md](SAFETY.md) and [safety/hazard-log.md](safety/hazard-log.md).
4. [spec/queries.md](spec/queries.md) for open questions.
5. [pacharanero/house-style](https://github.com/pacharanero/house-style/blob/main/AGENTS.md) - cross-repo standards, adopted here. The roadmap follows its [checkbox and stable `R<n>` code conventions](https://github.com/pacharanero/house-style/blob/main/specs.md#status-markers-in-roadmaps).

Requirements have IDs (for example `FR-ACT-002`), as do properties (`P1`), scenarios (`S1`) and hazards (`H01`). Reference them in test names or doc comments so they can be traced.

ADRs record decisions that have been made. Do not reopen them silently. If you believe one is wrong, write a new ADR proposing a change and flag it.

Build in the milestone order in [spec/09-roadmap.md](spec/09-roadmap.md). Do not start the desktop UI (M4) until the core simulator properties (M2) pass. M4 started while the first 1,000-case nightly (R23) was still running (Marcus Baw, 2026-11-14); R23 has since passed. Core fixes found by the nightly still take priority over UI work. Tick roadmap items (`[~]`, `[x]`) in the same commit as the work.

## Core invariants (hard rules)

- No telemetry, analytics or crash reporting that leaves the practice. No calls to third-party services.
- Never show a green or "connected" status unless the device can currently deliver an alarm to at least one other device (`FR-STS-003`, P8).
- The sender's "Delivered to N" count only ever comes from real Receipts (P10, H03).
- Raising an alarm must never make an alarm-like sound on the sender's device (ADR 0008).
- Pointer movement never cancels a hold (ADR 0009).
- The `core` module performs no I/O, reads no clocks and uses only injected randomness (ADR 0002).
- Decoding code must never panic on untrusted input. It is fuzzed.
- No patient data is ever handled, stored or transmitted.
- Do not copy the visual design, colours, iconography, sounds or wording of any commercial panic alarm product. Generate sounds programmatically and release them under CC0.
- Do not implement cryptographic primitives. Use the audited crates named in `spec/04-security.md`.
- Never log key material, enrolment tokens or message plaintext beyond the type and id.

## Toolchain and conventions

- Rust edition 2024, toolchain pinned in `rust-toolchain.toml`. Cargo workspace at the repo root.
- `#![forbid(unsafe_code)]` in the whole `panic-button` crate and in `panic-button-sim`. Platform FFI (audio endpoint, DPAPI, session detection) lives in clearly named `platform` modules in `apps/desktop`, with `// SAFETY:` comments. If the headless agent ever needs FFI, decide where in an ADR rather than relaxing the crate-wide rule.
- One published crate, `panic-button` (ADR 0016). Modules keep the dependency direction in `spec/02-architecture.md`, checked by `crates/panic-button/tests/boundaries.rs`; add a crate only when it has real reuse value outside this project.
- Libraries use `thiserror`. Binaries use `anyhow`. Logging uses `tracing`. CLIs use `clap` derive and follow house-style [rust-cli.md](https://github.com/pacharanero/house-style/blob/main/rust-cli.md).
- Frontend (M4 onwards): TypeScript (strict), Svelte 5, Vite in `apps/desktop`. `eslint`, `prettier --check` and `svelte-check` must pass.
- Dependencies must be AGPL-compatible. `cargo-deny` (licences, advisories, bans, sources) and `cargo audit` enforce this. Prefer well-maintained crates and check them against house-style [dependencies.md](https://github.com/pacharanero/house-style/blob/main/dependencies.md).
- Every source file starts with the SPDX header:
  ```
  // SPDX-FileCopyrightText: 2026 Open Health Technology Foundation contributors
  // SPDX-License-Identifier: AGPL-3.0-or-later WITH LicenseRef-PanicButton-app-store-exception
  ```
  Files that cannot carry a header are covered by `REUSE.toml`. `reuse lint` must pass.
- British English in UI strings and docs. Hyphens, not em dashes. Markdown is not hard-wrapped.

## Documented house-style exceptions

- **Desktop frontend:** Svelte 5 in `apps/desktop` (ADR 0003), not React + Mantine in `gui/`. Confirmed by Marcus Baw, 2026-11-14.
- **Supply-chain checks:** `cargo-deny` runs in addition to house-style `cargo audit`, because the spec requires licence and ban enforcement.
- **Clippy:** runs with `--all-features` as well as the house-style default.

## Workflow

- `s/test` - full test suite (unit, simulator scenarios and properties).
- `s/check-deep` - the slow checks CI no longer runs on push (256-case properties, netns scenarios, desktop app, fuzz smoke). Run it before pushing changes to core, net, agent or relay code. Do not add scheduled or per-push jobs that use Windows or macOS runners, or long runs, without asking: Actions minutes are limited.
- `s/lint` - `cargo fmt --check`, clippy, `cargo deny check` (if installed), `reuse lint` (if installed).
- `s/fuzz <target>` - run a fuzz target (needs nightly and `cargo-fuzz`).
- See [s/README.md](s/README.md).

## Testing rules

- Every new piece of functionality comes with tests in the same commit.
- Protocol and state-machine behaviour is tested in the deterministic simulator (`panic-button-sim`), including the properties in `spec/07-testing.md`.
- A failing property test is a release blocker. Do not weaken a property to make it pass. Fix the code, or write an ADR explaining why the property was wrong.
- Agent-written tests are not sufficient evidence for cryptography or safety-critical behaviour on their own. Prefer independent vectors (RFC test vectors, golden files reviewed by a human) where they exist, and flag what still needs human review.

## Before every commit

```sh
cargo fmt --all --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --workspace
```

Plus `cargo deny check` and `reuse lint` where installed. CI enforces all of these. Do not commit red.

## Git workflow

- Conventional Commits (`feat(core): ...`, `fix(net): ...`, `docs(spec): ...`). Mention roadmap codes where relevant (`implements R12`).
- Sign off every commit (`git commit -s`) per the DCO in `CONTRIBUTING.md`.
- **Merged branches:** after a PR merges, delete its task branch locally and on `origin`, then prune stale tracking refs. Marcus has approved this cleanup. First check that the intended base contains the full change, each branch tip still matches the merged PR head and no worktree or open PR uses the branch. If unsure, keep the branch and ask.
- Commit each validated coherent parcel without waiting to be asked.
- **Push policy:** while the repository has one active maintainer (Solo tier), agents working in a session with the maintainer may commit and push directly to `main` on `ohtf/panic-button` without waiting to be asked, because each change is an atomic, conventional commit that is easy to roll back (confirmed by Marcus Baw, 2026-11-14). Once a second regular contributor joins, switch to milestone branches `m<milestone>/<short-topic>` (for example `m2/alarm-state-crdt`) and PRs, one per milestone task where practical.
- PR descriptions: a two-or-three-line summary, then detail folded in `<details><summary>` (house-style [commits.md](https://github.com/pacharanero/house-style/blob/main/commits.md#pull-request-descriptions)).

## When the spec is ambiguous

Choose the safer option, implement it, record it as a short ADR (`spec/adr/NNNN-title.md`) and mention it in the commit or PR description. The safer option is the one that is more likely to deliver an alarm and less likely to mislead a user about whether it was delivered.

## Assurance

- Follow the house-style [class-wide fix directive](https://github.com/pacharanero/house-style/blob/main/agents.md#fix-the-class-not-just-the-instance).
- If behaviour that affects safety changes, update `safety/hazard-log.md` in the same change.

## Fetch, do not invent

- Licence texts are fetched, not typed (`LICENSE` from gnu.org; `CODE_OF_CONDUCT.md` from contributor-covenant.org).
- Pin GitHub Actions to full commit SHAs looked up at the time, never from memory.

## Scheduled runs

A nightly agent follows [spec/nightly.md](spec/nightly.md), the reviewed runbook for unattended runs. Its permissions are narrower than a session's: it never pushes to `main`, opens at most one pull request at a time, and merges only Dependabot pull requests that meet the runbook's rules.

## Approval required

Ask before publishing releases, creating tags, deleting branches outside the merged-branch cleanup above, force-pushing, changing repository settings or secrets, making the repository public, or posting issues or comments.

## Publicity

See house style `publicity.md`. Suggest posts at milestones; never post without approval.

- Owner: Open Health Technology Foundation (no social accounts of its own yet).
- Channels: Marcus Baw's Bluesky ([@marcusbaw.com](https://bsky.app/profile/marcusbaw.com)) and LinkedIn ([marcusbaw](https://www.linkedin.com/in/marcusbaw/)); the [Open Health Hub forum](https://openhealthhub.org/) for community announcements.
- Announcement conventions: say it is pre-alpha and ask for testers until a practice pilot starts; link the releases page or README, not a download.
