// SPDX-FileCopyrightText: 2026 Open Health Technology Foundation contributors
// SPDX-License-Identifier: AGPL-3.0-or-later WITH LicenseRef-PanicButton-app-store-exception

//! Panic Button network I/O drivers: UDP, TCP, mDNS, relay client and interface watch.
//!
//! The drivers turn sockets into core [`Input`]s and perform the core's
//! send [`Output`]s (`spec/02-architecture.md`, Runtime). They make no
//! protocol decisions.

pub mod interfaces;
pub mod mdns;
pub mod relay;
pub mod tcp;
pub mod udp;

use std::net::Ipv4Addr;

use crate::core::io::{Input, Output};
use tokio::sync::mpsc;

pub use interfaces::Interfaces;

#[derive(Debug, Clone)]
pub struct NetConfig {
    pub port: u16,
    pub multicast_group: Ipv4Addr,
    pub multicast_ttl: u32,
    /// Advertise and browse with mDNS.
    pub mdns: bool,
}

impl Default for NetConfig {
    fn default() -> Self {
        NetConfig {
            port: crate::proto::limits::DEFAULT_PORT,
            multicast_group: Ipv4Addr::from(crate::proto::limits::DEFAULT_MCAST_GROUP),
            multicast_ttl: 1,
            mdns: true,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum NetError {
    #[error("network I/O: {0}")]
    Io(#[from] std::io::Error),
}

/// The running drivers.
#[derive(Debug)]
pub struct Net {
    udp: udp::UdpDriver,
    tcp: tcp::TcpDriver,
    mdns: Option<mdns::Mdns>,
    interfaces: Interfaces,
}

impl Net {
    /// Binds sockets and starts receiving. Inputs go to `inputs`.
    pub async fn start(cfg: NetConfig, inputs: mpsc::Sender<Input>) -> Result<Net, NetError> {
        let interfaces = Interfaces::new();
        let current = interfaces.list();
        let tcp = tcp::TcpDriver::start(cfg.port, inputs.clone()).await?;
        // On Linux the UDP port lies in the range used for outgoing
        // connections (32768-60999), so another program can hold it for a
        // moment, for example a DNS lookup. Try again for up to 30 s
        // before giving up (R50).
        let mut attempt = 0;
        let udp = loop {
            match udp::UdpDriver::start(&cfg, &current, inputs.clone()) {
                Ok(u) => break u,
                Err(NetError::Io(e))
                    if e.kind() == std::io::ErrorKind::AddrInUse && attempt < 30 =>
                {
                    attempt += 1;
                    tracing::warn!("UDP port {} busy ({e}); trying again", cfg.port);
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
                Err(e) => return Err(e),
            }
        };
        let mdns = if cfg.mdns {
            match mdns::Mdns::start(tcp.port(), cfg.port, inputs.clone()) {
                Ok(m) => Some(m),
                Err(e) => {
                    tracing::warn!("mDNS unavailable: {e}");
                    None
                }
            }
        } else {
            None
        };
        let _ = inputs.send(Input::InterfacesChanged(current)).await;
        Ok(Net {
            udp,
            tcp,
            mdns,
            interfaces,
        })
    }

    /// The bound TCP port advertised in heartbeats, join requests and mDNS.
    pub fn tcp_port(&self) -> u16 {
        self.tcp.port()
    }

    /// Performs a send output. Other outputs are ignored.
    pub fn send(&self, o: &Output) {
        match o {
            Output::SendDatagram { dest, bytes } => self.udp.send(*dest, bytes.clone()),
            Output::SendStream { to, bytes } => self.tcp.send(*to, bytes.clone()),
            _ => {}
        }
    }

    /// Re-reads interfaces; returns an input if they changed.
    pub fn poll_interfaces(&mut self) -> Option<Input> {
        let changed = self.interfaces.refresh()?;
        self.udp.set_interfaces(&changed);
        Some(Input::InterfacesChanged(changed))
    }

    /// Updates the practice tag advertised by mDNS.
    pub fn set_mdns_tag(&mut self, tag: Option<[u8; 8]>) {
        if let Some(m) = self.mdns.as_mut() {
            m.set_tag(tag);
        }
    }
}

// Linux only: Windows lets a socket with SO_REUSEADDR take a busy port, so
// there is nothing to wait for.
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;

    /// PR-36 (`spec/03-protocol.md`, Transports): a UDP port held by
    /// another program at start is tried again every second, so Panic
    /// Button gets it once it is free.
    #[tokio::test]
    async fn a_busy_udp_port_is_tried_again() {
        let blocker = std::net::UdpSocket::bind("0.0.0.0:0").expect("bind");
        let port = blocker.local_addr().expect("addr").port();
        let freed = std::time::Instant::now();
        std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(1_500));
            drop(blocker);
        });
        let (tx, _rx) = mpsc::channel(64);
        let cfg = NetConfig {
            port,
            mdns: false,
            ..NetConfig::default()
        };
        let _net = Net::start(cfg, tx)
            .await
            .expect("started once the port was free");
        assert!(freed.elapsed() >= std::time::Duration::from_secs(1));
        assert_eq!(
            std::net::UdpSocket::bind(("0.0.0.0", port))
                .map_err(|e| e.kind())
                .err(),
            Some(std::io::ErrorKind::AddrInUse),
            "Panic Button holds the port"
        );
    }
}
