// SPDX-FileCopyrightText: 2026 Open Health Technology Foundation contributors
// SPDX-License-Identifier: AGPL-3.0-or-later WITH LicenseRef-PanicButton-app-store-exception

//! Which relay certificates the client accepts (`spec/04-security.md`,
//! threat table; SE-09), over real TLS on loopback and for both transports.

use std::io::{Read, Write};
use std::net::TcpListener;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair, date_time_ymd};
use rustls_pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::sync::mpsc;
use tokio::time::Instant;

use super::{Ctx, End, lp, tls_config, ws};

type Ca = CertifiedIssuer<'static, KeyPair>;

/// What the server saw of one connection: the request line, or why TLS
/// failed.
type Seen = Result<String, String>;

fn ca() -> Ca {
    let mut p = CertificateParams::default();
    p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    CertifiedIssuer::self_signed(p, KeyPair::generate().expect("key")).expect("CA")
}

/// A relay on loopback with a certificate for `name` from `ca`. It takes
/// one connection and answers any request with HTTP 503, so a client that
/// reports a 503 accepted the certificate.
fn relay(ca: &Ca, name: &str, expired: bool) -> (u16, std::thread::JoinHandle<Seen>) {
    let key = KeyPair::generate().expect("key");
    let mut p = CertificateParams::new(vec![name.to_owned()]).expect("params");
    if expired {
        p.not_before = date_time_ymd(2020, 1, 1);
        p.not_after = date_time_ymd(2021, 1, 1);
    }
    let cert = p.signed_by(&key, ca).expect("certificate");
    let key = PrivateKeyDer::from(PrivatePkcs8KeyDer::from(key.serialize_der()));
    #[allow(deprecated)] // As in `tls_config`.
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("versions")
        .with_no_client_auth()
        .with_single_cert(vec![cert.der().clone()], key)
        .expect("server config");
    let l = TcpListener::bind("127.0.0.1:0").expect("bind");
    let port = l.local_addr().expect("addr").port();
    let server = std::thread::spawn(move || {
        let (tcp, _) = l.accept().expect("accept");
        tcp.set_read_timeout(Some(Duration::from_secs(10)))
            .expect("timeout");
        let conn = rustls::ServerConnection::new(Arc::new(cfg)).expect("connection");
        let mut s = rustls::StreamOwned::new(conn, tcp);
        let mut head = Vec::new();
        let mut b = [0u8; 1];
        while !head.ends_with(b"\r\n\r\n") {
            s.read_exact(&mut b).map_err(|e| e.to_string())?;
            head.push(b[0]);
        }
        s.write_all(
            b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .expect("answer");
        s.conn.send_close_notify();
        s.flush().expect("flush");
        let head = String::from_utf8(head).expect("utf8");
        Ok(head.lines().next().unwrap_or_default().to_owned())
    });
    (port, server)
}

/// Runs one session against the relay at `localhost:port`.
async fn session(port: u16, ca_pem: Option<&Path>, long_poll: bool) -> End {
    let (inputs, _inputs_rx) = mpsc::channel(8);
    let (auth, _auth_rx) = mpsc::channel(1);
    let ctx = Ctx {
        id: 0,
        url: format!("wss://localhost:{port}/v1/ws"),
        inputs,
        auth,
        tls: tls_config(ca_pem).expect("TLS settings"),
        proxy: hyper_util::client::proxy::matcher::Matcher::builder().build(),
        force_long_poll: long_poll,
    };
    let (_out, mut out_rx) = mpsc::unbounded_channel();
    let mut cursor = None;
    if long_poll {
        let http = lp::http_client(&ctx).expect("HTTP client");
        let until = Instant::now() + Duration::from_secs(60);
        lp::session(&ctx, &http, &mut out_rx, &mut cursor, until).await
    } else {
        ws::session(&ctx, &mut out_rx, &mut cursor).await
    }
}

fn pem_file(ca: &Ca) -> tempfile::NamedTempFile {
    let mut f = tempfile::NamedTempFile::new().expect("file");
    f.write_all(ca.pem().as_bytes()).expect("write");
    f
}

/// The client gives up during TLS, before it sends any request. That is
/// `Lost`, never `Upgrade`: an untrusted WebSocket relay is not a reason to
/// switch to long-poll (`spec/06-relay.md`).
fn assert_refused(what: &str, end: &End, seen: &Seen) {
    assert!(
        matches!(end, End::Lost { why, was_connected: false } if !why.contains("503")),
        "{what}: {end:?}"
    );
    let e = seen.as_ref().expect_err(what);
    assert!(
        e.contains("alert"),
        "{what}: not refused by the client: {e}"
    );
}

#[tokio::test]
async fn se09_a_relay_certificate_from_relay_ca_pem_is_accepted() {
    let ca = ca();
    let pem = pem_file(&ca);
    for long_poll in [false, true] {
        let (port, server) = relay(&ca, "localhost", false);
        let end = session(port, Some(pem.path()), long_poll).await;
        let seen = server.join().expect("server").expect("TLS");
        if long_poll {
            assert!(
                matches!(&end, End::Lost { why, .. } if why.contains("503")),
                "{end:?}"
            );
            assert_eq!(seen, "POST /v1/lp/auth HTTP/1.1");
        } else {
            assert!(
                matches!(&end, End::Upgrade(why) if why.contains("503")),
                "{end:?}"
            );
            assert_eq!(seen, "GET /v1/ws HTTP/1.1");
        }
    }
}

#[tokio::test]
async fn se09_an_untrusted_relay_certificate_is_refused() {
    let (trusted, other) = (ca(), ca());
    let pem = pem_file(&trusted);
    for long_poll in [false, true] {
        for (what, issuer, name, expired, ca_pem) in [
            ("no relay_ca_pem", &trusted, "localhost", false, None),
            ("another CA", &other, "localhost", false, Some(pem.path())),
            (
                "another name",
                &trusted,
                "relay.example",
                false,
                Some(pem.path()),
            ),
            ("expired", &trusted, "localhost", true, Some(pem.path())),
        ] {
            let (port, server) = relay(issuer, name, expired);
            let end = session(port, ca_pem, long_poll).await;
            let seen = server.join().expect("server");
            assert_refused(&format!("{what}, long-poll {long_poll}"), &end, &seen);
        }
    }
}
