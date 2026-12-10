// SPDX-FileCopyrightText: 2026 Open Health Technology Foundation contributors
// SPDX-License-Identifier: AGPL-3.0-or-later WITH LicenseRef-PanicButton-app-store-exception

//! IPv4 interface discovery and change detection (polled every 5 s by the
//! agent; FR-NET-003).

use crate::core::io::InterfaceInfo;

#[derive(Debug, Default)]
pub struct Interfaces {
    last: Vec<InterfaceInfo>,
}

impl Interfaces {
    pub fn new() -> Self {
        let mut s = Interfaces::default();
        s.last = s.read();
        s
    }

    /// The usable IPv4 interfaces, most likely practice network first
    /// ([`rank`]): the system limits how many multicast groups one socket
    /// can join (20 by default on Linux), and a machine with many container
    /// bridges must not use them all up before its Wi-Fi or Ethernet.
    fn read(&self) -> Vec<InterfaceInfo> {
        let mut v: Vec<(u8, InterfaceInfo)> = if_addrs::get_if_addrs()
            .unwrap_or_default()
            .into_iter()
            .filter(|i| !i.is_loopback())
            .filter_map(|i| match i.addr {
                if_addrs::IfAddr::V4(a) => Some((
                    rank(&i.name, a.broadcast.is_some()),
                    InterfaceInfo {
                        addr: a.ip,
                        broadcast: a.broadcast,
                    },
                )),
                _ => None,
            })
            .filter(|(_, i)| !i.addr.is_link_local() && !i.addr.is_unspecified())
            .collect();
        v.sort_by_key(|(r, i)| (*r, i.addr));
        let mut seen = std::collections::HashSet::new();
        v.into_iter()
            .map(|(_, i)| i)
            .filter(|i| seen.insert(i.addr))
            .collect()
    }

    pub fn list(&self) -> Vec<InterfaceInfo> {
        self.last.clone()
    }

    /// Returns the new list if it changed.
    pub fn refresh(&mut self) -> Option<Vec<InterfaceInfo>> {
        let now = self.read();
        if now == self.last {
            None
        } else {
            self.last = now.clone();
            Some(now)
        }
    }
}

/// Interface names that are almost never the practice network: container
/// and VM bridges, VPNs and tunnels (Linux, macOS and Windows names).
const VIRTUAL: &[&str] = &[
    "docker",
    "br-",
    "veth",
    "virbr",
    "vboxnet",
    "vmnet",
    "podman",
    "cni",
    "flannel",
    "lxc",
    "lxd",
    "incus",
    "tailscale",
    "zt",
    "wg",
    "tun",
    "tap",
    "utun",
    "vethernet",
    "virtualbox",
    "vmware",
    "hyper-v",
    "wsl",
];

/// Lower is tried first: ordinary interfaces with a broadcast address, then
/// point-to-point ones, then virtual ones.
fn rank(name: &str, broadcast: bool) -> u8 {
    let name = name.to_ascii_lowercase();
    if VIRTUAL.iter().any(|v| name.starts_with(v)) {
        2
    } else if broadcast {
        0
    } else {
        1
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_practice_network_comes_before_bridges_and_tunnels() {
        assert_eq!(rank("wlan0", true), 0);
        assert_eq!(rank("eth0", true), 0);
        assert_eq!(rank("Ethernet 2", true), 0);
        assert_eq!(rank("ppp0", false), 1);
        for v in [
            "docker0",
            "br-0a92216b6704",
            "virbr0",
            "tailscale0",
            "vEthernet (WSL)",
            "utun3",
        ] {
            assert_eq!(rank(v, true), 2, "{v}");
        }
    }
}
