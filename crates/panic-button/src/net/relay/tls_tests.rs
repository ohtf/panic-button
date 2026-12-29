// SPDX-FileCopyrightText: 2026 Open Health Technology Foundation contributors
// SPDX-License-Identifier: AGPL-3.0-or-later WITH LicenseRef-PanicButton-app-store-exception

//! Which relay certificates the client accepts (`spec/04-security.md`,
//! threat table; SE-09), over real TLS on loopback and for both transports.

use std::io::{self, Write};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use rcgen::{
    BasicConstraints, CertificateParams, CertifiedIssuer, DnType, IsCa, KeyPair, date_time_ymd,
};
use rustls::AlertDescription;
use rustls_pki_types::{PrivateKeyDer, PrivatePkcs8KeyDer};
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio::time::{Instant, timeout};
use tokio_rustls::TlsAcceptor;

use super::{AUTH_TIMEOUT, Ctx, End, LONG_POLL_FOR, lp, tls_config, ws};

type Ca = CertifiedIssuer<'static, KeyPair>;
const HOST: &str = "127.0.0.1";

fn ca(name: &str) -> Ca {
    let mut p = CertificateParams::default();
    p.distinguished_name.push(DnType::CommonName, name);
    p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    CertifiedIssuer::self_signed(p, KeyPair::generate().expect("key")).expect("CA")
}

fn relay(ca: &Ca, name: &str, expired: bool) -> TlsAcceptor {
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
    TlsAcceptor::from(Arc::new(cfg))
}

/// Drain the headers before replying. Fail on EOF or an oversized request.
async fn request_line(stream: impl AsyncRead + Unpin) -> io::Result<String> {
    let mut lines = BufReader::new(stream.take(8 * 1024)).lines();
    let request = lines
        .next_line()
        .await?
        .ok_or(io::ErrorKind::UnexpectedEof)?;
    while let Some(line) = lines.next_line().await? {
        if line.is_empty() {
            return Ok(request);
        }
    }
    Err(io::ErrorKind::UnexpectedEof.into())
}

/// An alert during the handshake proves the client refused the certificate
/// before HTTP. Otherwise answer 503 so both clients stop after one request.
async fn serve(listener: TcpListener, acceptor: TlsAcceptor) -> Result<String, AlertDescription> {
    let (tcp, _) = listener.accept().await.expect("accept");
    let mut stream = match acceptor.accept(tcp).await {
        Ok(stream) => stream,
        Err(e) => match e.get_ref().and_then(|e| e.downcast_ref::<rustls::Error>()) {
            Some(rustls::Error::AlertReceived(alert)) => return Err(*alert),
            _ => panic!("unexpected TLS error: {e}"),
        },
    };
    let request = request_line(&mut stream).await.expect("HTTP request");
    stream
        .write_all(
            b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
        )
        .await
        .expect("answer");
    stream.flush().await.expect("flush");
    Ok(request)
}

async fn session(addr: SocketAddr, ca_pem: Option<&Path>, long_poll: bool) -> End {
    let (inputs, _inputs_rx) = mpsc::channel(8);
    let (auth, _auth_rx) = mpsc::channel(1);
    let ctx = Ctx {
        id: 0,
        url: format!("wss://{addr}/v1/ws"),
        inputs,
        auth,
        tls: tls_config(ca_pem).expect("TLS settings"),
        proxy: hyper_util::client::proxy::matcher::Matcher::builder().build(),
        force_long_poll: long_poll,
    };
    let (_out, mut out_rx) = mpsc::unbounded_channel();
    let mut cursor = None;
    if long_poll {
        // Keep loopback traffic local even on machines with a system proxy.
        let http = lp::http_client_builder(&ctx)
            .no_proxy()
            .build()
            .expect("HTTP client");
        let until = Instant::now() + LONG_POLL_FOR;
        lp::session(&ctx, &http, &mut out_rx, &mut cursor, until).await
    } else {
        ws::session(&ctx, &mut out_rx, &mut cursor).await
    }
}

async fn exchange(
    acceptor: TlsAcceptor,
    ca_pem: Option<&Path>,
    long_poll: bool,
) -> (End, Result<String, AlertDescription>) {
    let listener = TcpListener::bind((HOST, 0)).await.expect("bind");
    let addr = listener.local_addr().expect("loopback address");
    timeout(AUTH_TIMEOUT, async {
        tokio::join!(session(addr, ca_pem, long_poll), serve(listener, acceptor))
    })
    .await
    .expect("loopback TLS exchange timed out")
}

fn pem_file(ca: &Ca) -> tempfile::NamedTempFile {
    let mut f = tempfile::NamedTempFile::new().expect("file");
    f.write_all(ca.pem().as_bytes()).expect("write");
    f
}

#[tokio::test]
async fn se09_a_relay_certificate_from_relay_ca_pem_is_accepted() {
    let ca = ca("trusted");
    let pem = pem_file(&ca);
    for long_poll in [false, true] {
        let (end, seen) = exchange(relay(&ca, HOST, false), Some(pem.path()), long_poll).await;
        let seen = seen.expect("TLS");
        if long_poll {
            assert!(
                matches!(&end, End::Lost { why, was_connected: false } if why.contains("503")),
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
    use AlertDescription::{BadCertificate, CertificateExpired, UnknownCA};
    let (trusted, other) = (ca("trusted"), ca("other"));
    let pem = pem_file(&trusted);
    let configured = Some(pem.path());
    for long_poll in [false, true] {
        for (what, server, ca_pem, expected) in [
            (
                "no relay_ca_pem",
                relay(&trusted, HOST, false),
                None,
                UnknownCA,
            ),
            (
                "another CA",
                relay(&other, HOST, false),
                configured,
                UnknownCA,
            ),
            (
                "another name",
                relay(&trusted, "relay.example", false),
                configured,
                BadCertificate,
            ),
            (
                "expired",
                relay(&trusted, HOST, true),
                configured,
                CertificateExpired,
            ),
        ] {
            let (end, seen) = exchange(server, ca_pem, long_poll).await;
            assert_eq!(seen, Err(expected), "{what}, long-poll {long_poll}");
            // A TLS failure must not trigger the WebSocket upgrade fallback.
            assert!(
                matches!(
                    end,
                    End::Lost {
                        was_connected: false,
                        ..
                    }
                ),
                "{what}, long-poll {long_poll}: {end:?}"
            );
        }
    }
}
