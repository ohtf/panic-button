// SPDX-FileCopyrightText: 2026 Open Health Technology Foundation contributors
// SPDX-License-Identifier: AGPL-3.0-or-later WITH LicenseRef-PanicButton-app-store-exception

//! Offline setup on a data directory, shared by the CLI and the desktop
//! app: create a practice (flow A in `spec/04-security.md`), create an
//! enrolment token (flow B), and make a new recovery kit.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use crate::core::bootstrap::{new_device_keys, new_practice};
use crate::core::rng::CoreRng;
use crate::crypto::recovery::{
    KdfParams, RecoveryContents, RecoveryKit, check_passphrase, open_kit, seal_kit,
};
use crate::crypto::token::{TokenRequest, create_token};
use crate::crypto::{CryptoError, TrustStore};
use crate::proto::{Cbor, Cert, CertSerial, DeviceId, PracticeId, TokenId};
use crate::store::Store;
use anyhow::{Context, bail};

const DAY_MS: u64 = 24 * 60 * 60 * 1000;

fn wall_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Writes a new file readable only by its owner; fails if it exists.
pub fn write_private(path: &Path, bytes: &[u8]) -> anyhow::Result<()> {
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut f = opts
        .open(path)
        .with_context(|| format!("creating {} (it must not already exist)", path.display()))?;
    f.write_all(bytes)?;
    f.sync_all()?;
    Ok(())
}

fn open_store(dir: &Path) -> anyhow::Result<Store> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(Store::open(&dir.join("panic-button.db"))?)
}

/// Take ownership so the decrypted root is dropped before verification.
type SealKit = fn(RecoveryContents, &str, &mut CoreRng) -> Result<RecoveryKit, CryptoError>;

fn seal_recovery_kit(
    contents: RecoveryContents,
    pass: &str,
    rng: &mut CoreRng,
) -> Result<RecoveryKit, CryptoError> {
    seal_kit(&contents, pass, rng.bytes(), rng.bytes(), KdfParams::V1)
}

/// SE-25: check the encoded kit before writing, then compare the saved
/// bytes so we need only one passphrase check. Never overwrite a kit.
fn write_checked_kit(
    path: &Path,
    kit: &RecoveryKit,
    pass: &str,
    practice_id: PracticeId,
    root_pub: [u8; 32],
) -> anyhow::Result<()> {
    let bytes = kit.to_cbor();
    let check = open_kit(&RecoveryKit::from_cbor(&bytes)?, pass)?;
    if check.practice_id != practice_id || check.root.public() != root_pub {
        bail!("recovery kit check failed");
    }
    drop(check);
    write_private(path, &bytes)?;
    verify_saved_kit(path, &bytes)
        .with_context(|| format!("cannot verify the saved recovery kit at {}", path.display()))
}

fn verify_saved_kit(path: &Path, expected: &[u8]) -> anyhow::Result<()> {
    // One extra byte detects appended data without reading an unbounded file.
    let mut saved = Vec::new();
    std::fs::File::open(path)?
        .take(expected.len() as u64 + 1)
        .read_to_end(&mut saved)?;
    if saved != expected {
        bail!("the saved file differs from the checked kit");
    }
    Ok(())
}

/// What a new practice needs to be registered elsewhere (for example with
/// a relay operator).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPractice {
    pub name: String,
    pub practice_id: String,
    pub root_pub: String,
    pub admin_device: String,
    pub recovery_kit: PathBuf,
}

/// Is this data directory already enrolled in a practice?
pub fn is_enrolled(dir: &Path) -> anyhow::Result<bool> {
    if !dir.join("panic-button.db").exists() {
        return Ok(false);
    }
    Ok(Store::open(&dir.join("panic-button.db"))?
        .load()?
        .practice
        .is_some())
}

/// Creates a practice on `dir`; this device becomes its first admin. The
/// recovery kit is sealed with `passphrase` (checked first: at least 12
/// characters) and written to `kit_path`, which must not exist. Deriving
/// the kit key takes a few seconds.
pub fn init_practice(
    dir: &Path,
    name: &str,
    label: &str,
    passphrase: &str,
    kit_path: &Path,
) -> anyhow::Result<NewPractice> {
    init_practice_with(dir, name, label, passphrase, kit_path, seal_recovery_kit)
}

fn init_practice_with(
    dir: &Path,
    name: &str,
    label: &str,
    passphrase: &str,
    kit_path: &Path,
    seal: SealKit,
) -> anyhow::Result<NewPractice> {
    check_passphrase(passphrase)?;
    if name.trim().is_empty() {
        bail!("the practice needs a name");
    }
    let mut store = open_store(dir)?;
    if store.load()?.practice.is_some() {
        bail!("{} already belongs to a practice", dir.display());
    }
    let mut rng = CoreRng::from_seed(crate::agent::runtime::os_seed()?);
    let keys = match store.load_identity()? {
        Some(k) => k,
        None => {
            let k = new_device_keys(&mut rng);
            store.save_identity(&k)?;
            k
        }
    };
    let now = wall_now();
    let np = new_practice(&mut rng, &keys, name.trim(), label, now);
    let practice = np.state.practice.clone().context("practice")?;
    let contents = RecoveryContents {
        practice_id: practice.practice_id,
        practice_name: practice.name.clone(),
        root: np.root,
        created_at: now,
    };
    let kit = seal(contents, passphrase, &mut rng)?;
    write_checked_kit(
        kit_path,
        &kit,
        passphrase,
        practice.practice_id,
        practice.root_pub,
    )?;
    store.apply_all(np.state.to_ops().iter())?;
    Ok(NewPractice {
        name: practice.name,
        practice_id: practice.practice_id.to_hex(),
        root_pub: DeviceId(practice.root_pub).to_hex(),
        admin_device: keys.device_id().to_hex(),
        recovery_kit: kit_path.to_path_buf(),
    })
}

/// A recovery kit written by [`new_recovery_kit`].
#[derive(Debug, Clone)]
pub struct NewKit {
    pub practice: String,
    pub path: PathBuf,
}

/// Opens a kit file, with errors in words for staff.
fn open_kit_file(path: &Path, pass: &str) -> anyhow::Result<RecoveryContents> {
    let bytes = std::fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    let kit = RecoveryKit::from_cbor(&bytes)
        .map_err(|_| anyhow::anyhow!("that file is not a Panic Button recovery kit"))?;
    open_kit(&kit, pass)
        .map_err(|_| anyhow::anyhow!("the passphrase does not open this recovery kit"))
}

/// Writes a new recovery kit for the same practice with a new passphrase
/// ("Create a new recovery kit", `spec/05-desktop-agent.md`). Nothing in the
/// practice changes, so the old kit keeps working: destroy it once the new
/// one is stored safely. If `dir` belongs to a practice, the kit must be
/// for that practice. Opening and sealing take a few seconds each.
pub fn new_recovery_kit(
    dir: Option<&Path>,
    old_kit: &Path,
    old_pass: &str,
    new_kit: &Path,
    new_pass: &str,
) -> anyhow::Result<NewKit> {
    new_recovery_kit_with(dir, old_kit, old_pass, new_kit, new_pass, seal_recovery_kit)
}

fn new_recovery_kit_with(
    dir: Option<&Path>,
    old_kit: &Path,
    old_pass: &str,
    new_kit: &Path,
    new_pass: &str,
    seal: SealKit,
) -> anyhow::Result<NewKit> {
    check_passphrase(new_pass)?;
    if new_kit.exists() {
        bail!("{} already exists; choose another name", new_kit.display());
    }
    let mut contents = open_kit_file(old_kit, old_pass)?;
    let root_pub = contents.root.public();
    if let Some(dir) = dir
        && dir.join("panic-button.db").exists()
        && let Some(p) = open_store(dir)?.load()?.practice
    {
        if p.practice_id != contents.practice_id {
            bail!(
                "this recovery kit is for {}, not {}",
                contents.practice_name,
                p.name
            );
        }
        if p.root_pub != root_pub {
            bail!("this recovery kit has the wrong root key for {}", p.name);
        }
    }
    let practice_id = contents.practice_id;
    let practice = contents.practice_name.clone();
    contents.created_at = wall_now();
    let mut rng = CoreRng::from_seed(crate::agent::runtime::os_seed()?);
    let kit = seal(contents, new_pass, &mut rng)?;
    write_checked_kit(new_kit, &kit, new_pass, practice_id, root_pub)?;
    Ok(NewKit {
        practice,
        path: new_kit.to_path_buf(),
    })
}

/// Settings an installer passes in (the MSI's public properties,
/// `spec/08-deployment.md`). Empty strings count as not given.
#[derive(Debug, Clone, Default)]
pub struct InstallSettings {
    /// An enrolment token.
    pub token: String,
    /// A file holding an enrolment token, for example on a network share.
    pub token_file: String,
    pub room: String,
    pub relay_url: String,
    /// Comma-separated `host:port` list.
    pub seed_peers: String,
}

impl InstallSettings {
    fn is_empty(&self) -> bool {
        [
            &self.token,
            &self.token_file,
            &self.room,
            &self.relay_url,
            &self.seed_peers,
        ]
        .iter()
        .all(|s| s.trim().is_empty())
    }
}

/// Writes installer settings into the machine config at `config`, keeping
/// whatever else is there. A token (inline or from a file) is checked and
/// copied to `enrol_token`, which the config then names, so it is not
/// written into the config itself. Relay URLs and seed peers are added to
/// any already set. With no settings, nothing changes. The result must load
/// as a valid config, or nothing is written.
pub fn write_install_settings(
    config: &Path,
    enrol_token: &Path,
    s: &InstallSettings,
) -> anyhow::Result<()> {
    use toml::{Table, Value};
    if s.is_empty() {
        return Ok(());
    }
    let mut doc: Table = match std::fs::read_to_string(config) {
        Ok(text) => text
            .parse()
            .with_context(|| format!("reading {}", config.display()))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Table::new(),
        Err(e) => return Err(e).with_context(|| format!("reading {}", config.display())),
    };
    fn section<'a>(doc: &'a mut Table, name: &str) -> anyhow::Result<&'a mut Table> {
        doc.entry(name)
            .or_insert_with(|| Value::Table(Table::new()))
            .as_table_mut()
            .with_context(|| format!("[{name}] in the config is not a table"))
    }
    fn add_to_list(t: &mut Table, key: &str, items: &[String]) -> anyhow::Result<()> {
        let list = t
            .entry(key)
            .or_insert_with(|| Value::Array(Vec::new()))
            .as_array_mut()
            .with_context(|| format!("{key} in the config is not a list"))?;
        for i in items {
            if !list.iter().any(|v| v.as_str() == Some(i)) {
                list.push(Value::String(i.clone()));
            }
        }
        Ok(())
    }

    let token = if !s.token.trim().is_empty() {
        Some(s.token.trim().to_owned())
    } else if !s.token_file.trim().is_empty() {
        let p = Path::new(s.token_file.trim());
        Some(
            std::fs::read_to_string(p)
                .with_context(|| format!("reading the enrolment token {}", p.display()))?
                .trim()
                .to_owned(),
        )
    } else {
        None
    };
    if let Some(t) = &token {
        crate::proto::Token::parse(t)
            .map_err(|e| anyhow::anyhow!("that is not a valid enrolment token: {e}"))?;
        let e = section(&mut doc, "enrolment")?;
        e.remove("token");
        e.insert(
            "token_file".into(),
            Value::String(enrol_token.display().to_string()),
        );
    }
    if !s.room.trim().is_empty() {
        section(&mut doc, "device")?.insert("room".into(), Value::String(s.room.trim().into()));
    }
    let relays: Vec<String> = [s.relay_url.trim()]
        .into_iter()
        .filter(|r| !r.is_empty())
        .map(str::to_owned)
        .collect();
    let seeds: Vec<String> = s
        .seed_peers
        .split(',')
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(str::to_owned)
        .collect();
    if !relays.is_empty() {
        add_to_list(section(&mut doc, "network")?, "relay_urls", &relays)?;
    }
    if !seeds.is_empty() {
        add_to_list(section(&mut doc, "network")?, "seed_peers", &seeds)?;
    }

    let text = toml::to_string(&doc)?;
    crate::agent::config::ConfigFile::parse(&text, config)
        .context("the installer settings do not make a valid config")?;
    let write = |path: &Path, ext: &str, body: &str| -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension(ext);
        std::fs::write(&tmp, body)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    };
    if let Some(t) = &token {
        write(enrol_token, "token.tmp", &format!("{t}\n"))
            .with_context(|| format!("writing {}", enrol_token.display()))?;
    }
    write(config, "toml.tmp", &text).with_context(|| format!("writing {}", config.display()))?;
    Ok(())
}

/// A new enrolment token, as text to hand over.
#[derive(Debug, Clone)]
pub struct NewToken {
    pub token_id: String,
    pub expires_at: u64,
    pub text: String,
}

/// Options for [`create_enrolment_token`].
#[derive(Debug, Clone, Default)]
pub struct TokenOptions {
    pub days: u64,
    pub label: String,
    pub relay_urls: Vec<String>,
    pub seed_peers: Vec<String>,
}

/// Creates an enrolment token on an admin device's data directory. The
/// token text is a secret: treat it like a password.
pub fn create_enrolment_token(dir: &Path, o: &TokenOptions) -> anyhow::Result<NewToken> {
    if o.days == 0 || o.days > 365 {
        bail!("a token lasts 1 to 365 days");
    }
    let store = Store::open(&dir.join("panic-button.db"))?;
    let keys = store
        .load_identity()?
        .context("this data directory has no identity")?;
    let state = store.load()?;
    let practice = state
        .practice
        .clone()
        .context("this device is not enrolled")?;
    let now = wall_now();
    let mut trust = TrustStore::new(practice.practice_id, practice.root_pub);
    for raw in &state.certs {
        if let Ok(c) = Cert::from_cbor(raw) {
            let _ = trust.add_cert(c);
        }
    }
    if !trust.is_admin(&keys.device_id(), now) {
        bail!("this device is not a Practice Admin");
    }
    let key = state
        .group_keys
        .iter()
        .max_by_key(|k| (k.epoch, k.key.rotation_rank()))
        .context("no group key")?;
    let chain: Vec<Vec<u8>> = trust
        .chain_for(&keys.device_id(), now)
        .context("no valid admin chain")?
        .iter()
        .map(|c| c.to_cbor())
        .collect();
    let mut rng = CoreRng::from_seed(crate::agent::runtime::os_seed()?);
    let token_id = TokenId(rng.bytes());
    let (token, enroller_cert) = create_token(
        &keys,
        rng.bytes(),
        &key.key,
        TokenRequest {
            practice_id: practice.practice_id,
            practice_name: practice.name.clone(),
            root_pub: practice.root_pub,
            label: o.label.clone(),
            token_id,
            enroller_serial: CertSerial(rng.bytes()),
            issued_at: now,
            expires_at: now + o.days * DAY_MS,
            epoch: key.epoch,
            relay_urls: o.relay_urls.clone(),
            seed_peers: o.seed_peers.clone(),
            network: Default::default(),
            issuer_chain: chain,
        },
    )?;
    store.apply(&crate::core::persist::PersistOp::AddCert(
        enroller_cert.to_cbor(),
    ))?;
    Ok(NewToken {
        token_id: token_id.to_hex(),
        expires_at: token.expires_at,
        text: token.to_token_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn install_settings_write_and_merge() {
        let d = tempfile::tempdir().expect("tempdir");
        let dir = d.path().join("state");
        init_practice(
            &dir,
            "Test Surgery",
            "Reception",
            "a long enough passphrase",
            &d.path().join("kit"),
        )
        .expect("init");
        let token = create_enrolment_token(
            &dir,
            &TokenOptions {
                days: 1,
                label: "msi".into(),
                ..Default::default()
            },
        )
        .expect("token")
        .text;
        let share = d.path().join("practice.token");
        std::fs::write(&share, format!("{token}\n")).expect("write");
        let cfg = d.path().join("pd").join("config.toml");
        let enrol = d.path().join("pd").join("enrol.token");

        // Nothing given: nothing written.
        write_install_settings(&cfg, &enrol, &InstallSettings::default()).expect("empty");
        assert!(!cfg.exists());

        // A fresh install.
        write_install_settings(
            &cfg,
            &enrol,
            &InstallSettings {
                token_file: share.display().to_string(),
                room: "Consulting Room 4".into(),
                relay_url: "wss://relay.example/v1/ws".into(),
                seed_peers: " 10.0.0.5:47474, ,10.0.0.6:47474".into(),
                ..Default::default()
            },
        )
        .expect("fresh");
        let c = crate::agent::config::ConfigFile::load(&cfg).expect("valid config");
        assert_eq!(c.device.room.as_deref(), Some("Consulting Room 4"));
        assert_eq!(c.enrolment.token_file.as_deref(), Some(enrol.as_path()));
        assert_eq!(c.enrolment.token, None);
        assert_eq!(
            c.network.seed_peers,
            vec!["10.0.0.5:47474", "10.0.0.6:47474"]
        );
        assert_eq!(
            std::fs::read_to_string(&enrol).expect("token").trim(),
            token
        );

        // An upgrade with one more relay keeps everything else.
        let before = std::fs::read_to_string(&cfg).expect("read");
        std::fs::write(&cfg, format!("profile = \"home\"\n{before}")).expect("write");
        write_install_settings(
            &cfg,
            &enrol,
            &InstallSettings {
                relay_url: "wss://relay2.example/v1/ws".into(),
                ..Default::default()
            },
        )
        .expect("upgrade");
        let c = crate::agent::config::ConfigFile::load(&cfg).expect("valid config");
        assert!(c.quit_in_tray(), "the home profile was kept");
        assert_eq!(c.device.room.as_deref(), Some("Consulting Room 4"));
        assert_eq!(c.network.relay_urls.len(), 2);

        // A bad token changes nothing.
        let before = std::fs::read_to_string(&cfg).expect("read");
        let e = write_install_settings(
            &cfg,
            &enrol,
            &InstallSettings {
                token: "not a token".into(),
                room: "Elsewhere".into(),
                ..Default::default()
            },
        )
        .expect_err("bad token");
        assert!(e.to_string().contains("not a valid enrolment token"), "{e}");
        assert_eq!(std::fs::read_to_string(&cfg).expect("read"), before);
    }

    /// Flow A, step 5 (`spec/04-security.md`): after setup the practice
    /// root key is only in the recovery kit, not in any file this computer
    /// keeps.
    #[test]
    fn the_root_key_is_not_kept_after_setup() {
        let d = tempfile::tempdir().expect("tempdir");
        let dir = d.path().join("state");
        let kit = d.path().join("kit");
        init_practice(
            &dir,
            "Test Surgery",
            "Reception",
            "the first passphrase",
            &kit,
        )
        .expect("init");
        let root = open_kit_file(&kit, "the first passphrase")
            .expect("open")
            .root
            .to_secret();
        let mut files = 0;
        for e in std::fs::read_dir(&dir).expect("read dir") {
            let bytes = std::fs::read(e.expect("entry").path()).expect("read");
            files += 1;
            assert!(
                !bytes.windows(32).any(|w| w == root),
                "the root key is on disk"
            );
        }
        assert!(files > 0);
    }

    // Change one field at a time. Each case still produces a valid encrypted kit.
    const BAD_SEALS: [(&str, SealKit, &str); 3] = [
        (
            "wrong passphrase",
            |contents, _, rng| seal_recovery_kit(contents, "not what the user typed", rng),
            "wrong passphrase",
        ),
        (
            "wrong practice",
            |mut contents, pass, rng| {
                contents.practice_id.0[0] ^= 1;
                seal_recovery_kit(contents, pass, rng)
            },
            "recovery kit check failed",
        ),
        (
            "wrong root",
            |mut contents, pass, rng| {
                contents.root = crate::crypto::keys::SigningSecret::from_secret(rng.bytes());
                seal_recovery_kit(contents, pass, rng)
            },
            "recovery kit check failed",
        ),
    ];

    /// SE-25, H12: a bad kit or a failed save must leave setup retryable.
    #[test]
    fn setup_stops_if_the_kit_cannot_be_reopened() {
        let d = tempfile::tempdir().expect("tempdir");
        let dir = d.path().join("state");
        let kit = d.path().join("kit");
        let pass = "the first passphrase";
        let state = || open_store(&dir).expect("store").load().expect("load");
        for (reason, seal, expected) in BAD_SEALS {
            let err = init_practice_with(&dir, "Test Surgery", "Reception", pass, &kit, seal)
                .expect_err(reason);
            assert!(err.to_string().contains(expected), "{reason}: {err}");
            assert!(!kit.exists(), "{reason}: a kit was written");
            assert_eq!(state(), Default::default(), "{reason}");
        }

        let occupied = d.path().join("existing.kit");
        std::fs::write(&occupied, b"keep me").expect("occupy path");
        let err = init_practice(&dir, "Test Surgery", "Reception", pass, &occupied)
            .expect_err("file exists");
        assert_eq!(
            err.downcast_ref::<std::io::Error>()
                .expect("I/O error")
                .kind(),
            std::io::ErrorKind::AlreadyExists
        );
        assert_eq!(std::fs::read(occupied).expect("read"), b"keep me");
        assert_eq!(state(), Default::default());

        init_practice(&dir, "Test Surgery", "Reception", pass, &kit).expect("retry");
        let practice = state().practice.expect("enrolled");
        let saved = open_kit_file(&kit, pass).expect("open saved kit");
        assert_eq!(saved.practice_id, practice.practice_id);
        assert_eq!(saved.root.public(), practice.root_pub);
    }

    /// The same check when an admin makes a new kit: a bad one is not
    /// written, and the old kit still opens.
    #[test]
    fn a_new_kit_that_cannot_be_reopened_is_not_written() {
        let d = tempfile::tempdir().expect("tempdir");
        let dir = d.path().join("state");
        let (old, new) = (d.path().join("old.kit"), d.path().join("new.kit"));
        let (first, second) = ("the first passphrase", "the second passphrase");
        init_practice(&dir, "Test Surgery", "Reception", first, &old).expect("init");
        let original = std::fs::read(&old).expect("read original");
        for (reason, seal, expected) in BAD_SEALS {
            let err = new_recovery_kit_with(Some(&dir), &old, first, &new, second, seal)
                .expect_err(reason);
            assert!(err.to_string().contains(expected), "{reason}: {err}");
            assert!(!new.exists(), "{reason}: a kit was written");
            assert_eq!(std::fs::read(&old).expect("read old"), original, "{reason}");
        }
        assert!(open_kit_file(&old, first).is_ok());
    }

    /// SE-25: two files with an identical prefix need not be the same kit.
    #[test]
    fn saved_kit_must_match_the_checked_bytes_exactly() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("kit");
        for bytes in [b"ki".as_slice(), b"kit!", b"kid"] {
            std::fs::write(&path, bytes).expect("write");
            verify_saved_kit(&path, b"kit").expect_err("changed file");
        }
    }

    /// H12: an old kit with the right ID but the wrong root cannot restore
    /// admin access. Do not give the user a replacement for it.
    #[test]
    fn replacement_checks_the_old_root_against_the_enrolled_practice() {
        let dir = tempfile::tempdir().expect("tempdir");
        let old = dir.path().join("old.kit");
        let new = dir.path().join("new.kit");
        let pass = "the first passphrase";
        let practice =
            init_practice(dir.path(), "Test Surgery", "Reception", pass, &old).expect("init");
        let mut contents = open_kit_file(&old, pass).expect("open");
        let mut rng = CoreRng::from_seed([7; 32]);
        contents.root = crate::crypto::keys::SigningSecret::from_secret(rng.bytes());
        let other = seal_recovery_kit(contents, pass, &mut rng).expect("seal");
        let wrong = dir.path().join("wrong.kit");
        write_private(&wrong, &other.to_cbor()).expect("save");
        let err = new_recovery_kit(
            Some(dir.path()),
            &wrong,
            pass,
            &new,
            "the second passphrase",
        )
        .expect_err("wrong root");
        assert!(err.to_string().contains("wrong root key"), "{err}");
        assert!(!new.exists());

        // With no local practice, the old kit itself supplies the identity.
        new_recovery_kit(None, &old, pass, &new, "the second passphrase").expect("offline");
        let saved = open_kit_file(&new, "the second passphrase").expect("open new");
        assert_eq!(saved.practice_id.to_hex(), practice.practice_id);
        assert_eq!(DeviceId(saved.root.public()).to_hex(), practice.root_pub);
    }

    /// The name typed at setup is what colleagues see for this computer,
    /// not only the name in its certificate.
    #[test]
    fn the_setup_name_becomes_this_computers_name() {
        let d = tempfile::tempdir().expect("tempdir");
        let dir = d.path().join("state");
        let p = init_practice(
            &dir,
            "Test Surgery",
            " Practice Manager ",
            "the first passphrase",
            &d.path().join("kit"),
        )
        .expect("init");
        let st = open_store(&dir).expect("store").load().expect("load");
        let own = crate::proto::DeviceSettings::from_cbor(&st.own_settings.expect("own settings"))
            .expect("decode");
        assert_eq!(own.target.to_hex(), p.admin_device);
        assert_eq!(own.label.as_deref(), Some("Practice Manager"));
        assert_eq!(own.room, None);
    }

    #[test]
    fn new_recovery_kit_opens_with_the_new_passphrase_only() {
        let d = tempfile::tempdir().expect("tempdir");
        let dir = d.path().join("state");
        let old = d.path().join("old.kit");
        let p = init_practice(
            &dir,
            "Test Surgery",
            "Reception",
            "the first passphrase",
            &old,
        )
        .expect("init");
        let new = d.path().join("new.kit");
        let k = new_recovery_kit(
            Some(&dir),
            &old,
            "the first passphrase",
            &new,
            "the second passphrase",
        )
        .expect("new kit");
        assert_eq!(k.practice, "Test Surgery");
        let c = open_kit_file(&new, "the second passphrase").expect("open new");
        assert_eq!(DeviceId(c.root.public()).to_hex(), p.root_pub);
        assert!(open_kit_file(&new, "the first passphrase").is_err());
        // The old kit still works.
        assert!(open_kit_file(&old, "the first passphrase").is_ok());

        let e = |r: anyhow::Result<NewKit>| r.expect_err("should fail").to_string();
        let other = d.path().join("other.kit");
        assert!(
            e(new_recovery_kit(
                None,
                &old,
                "the wrong passphrase",
                &other,
                "the second passphrase"
            ))
            .contains("does not open")
        );
        assert!(
            e(new_recovery_kit(
                None,
                &old,
                "the first passphrase",
                &new,
                "the second passphrase"
            ))
            .contains("already exists")
        );
        assert!(
            e(new_recovery_kit(
                None,
                &old,
                "the first passphrase",
                &other,
                "short"
            ))
            .contains("12")
        );
        assert!(!other.exists());

        // A kit for another practice is refused on this device.
        let dir2 = d.path().join("state2");
        let old2 = d.path().join("old2.kit");
        init_practice(
            &dir2,
            "Other Surgery",
            "Desk",
            "the other passphrase",
            &old2,
        )
        .expect("init 2");
        assert!(
            e(new_recovery_kit(
                Some(&dir),
                &old2,
                "the other passphrase",
                &other,
                "the second passphrase"
            ))
            .contains("Other Surgery")
        );
    }

    #[test]
    fn practice_then_token() {
        let d = tempfile::tempdir().expect("tempdir");
        let dir = d.path().join("state");
        assert!(!is_enrolled(&dir).expect("check"));
        assert!(init_practice(&dir, "T", "Reception", "short", &d.path().join("kit")).is_err());
        let p = init_practice(
            &dir,
            "Test Surgery",
            "Reception",
            "a long enough passphrase",
            &d.path().join("kit"),
        )
        .expect("init");
        assert_eq!(p.name, "Test Surgery");
        assert!(is_enrolled(&dir).expect("check"));
        assert!(
            init_practice(
                &dir,
                "Again",
                "x",
                "a long enough passphrase",
                &d.path().join("k2")
            )
            .is_err()
        );
        let t = create_enrolment_token(
            &dir,
            &TokenOptions {
                days: 1,
                label: "test".into(),
                ..Default::default()
            },
        )
        .expect("token");
        assert!(crate::proto::Token::parse(&t.text).is_ok());
        assert!(
            create_enrolment_token(
                &dir,
                &TokenOptions {
                    days: 0,
                    ..Default::default()
                }
            )
            .is_err()
        );
    }
}
