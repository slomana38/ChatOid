use std::net::{IpAddr, SocketAddr};

use anyhow::{Context, Result};

pub(crate) const INSTALL_GUIDE: &str = "https://tailscale.com/docs/install";

#[derive(Clone, Copy)]
pub(crate) enum BindTarget {
    Address(SocketAddr),
    Tailscale(u16),
}

impl BindTarget {
    pub fn resolve(self) -> Result<SocketAddr> {
        match self {
            Self::Address(address) => Ok(address),
            Self::Tailscale(port) => {
                let ip = addresses()
                    .context("Özel VPN denetlenemedi")?
                    .first()
                    .copied()
                    .context("Özel VPN hazır değil. Tailscale’i açıp aynı özel ağa katıl.")?;
                Ok(SocketAddr::new(ip, port))
            }
        }
    }
}

pub(crate) fn tailscale_range(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => {
            let [a, b, c, _] = ip.octets();
            a == 100
                && (64..=127).contains(&b)
                && !(b == 100 && (c == 0 || c == 100))
                && !(b == 115 && (c == 92 || c == 93))
                && ip.octets() != [100, 101, 102, 103]
        }
        IpAddr::V6(ip) => {
            let segments = ip.segments();
            segments[..3] == [0xfd7a, 0x115c, 0xa1e0]
                && segments != [0xfd7a, 0x115c, 0xa1e0, 0, 0, 0, 0, 0x53]
        }
    }
}

pub(crate) fn tailscale_interface(name: &str, ip: IpAddr) -> bool {
    let name = name.to_ascii_lowercase();
    let numbered =
        |suffix: &str| !suffix.is_empty() && suffix.bytes().all(|byte| byte.is_ascii_digit());
    let matches_name = if cfg!(windows) {
        name == "tailscale" || name.strip_prefix("tailscale ").is_some_and(numbered)
    } else {
        name.strip_prefix("tailscale").is_some_and(numbered)
    };
    matches_name && tailscale_range(ip)
}

pub(crate) fn addresses() -> std::io::Result<Vec<IpAddr>> {
    let interfaces = if_addrs::get_if_addrs()?;
    Ok(detected_addresses(
        interfaces
            .iter()
            .map(|adapter| (adapter.name.as_str(), adapter.ip())),
    ))
}

pub(crate) fn detected_addresses<'a>(
    adapters: impl IntoIterator<Item = (&'a str, IpAddr)>,
) -> Vec<IpAddr> {
    let mut found: Vec<_> = adapters
        .into_iter()
        .filter_map(|(name, ip)| tailscale_interface(name, ip).then_some(ip))
        .collect();
    found.sort_unstable_by_key(|ip| (ip.is_ipv6(), *ip));
    found.dedup();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vpn_detection_requires_both_the_adapter_and_an_eligible_address() {
        let name = if cfg!(windows) {
            "Tailscale"
        } else {
            "tailscale0"
        };
        for address in ["100.84.25.3", "fd7a:115c:a1e0::42"] {
            let ip = address.parse().unwrap();
            assert!(tailscale_interface(name, ip));
            assert!(!tailscale_interface("Wi-Fi", ip));
        }
        for address in [
            "100.100.100.100",
            "100.100.0.10",
            "192.168.1.2",
            "fd00::42",
            "127.0.0.1",
        ] {
            assert!(!tailscale_interface(name, address.parse().unwrap()));
        }
    }

    #[test]
    fn vpn_detection_prefers_ipv4_and_does_not_choose_other_adapters() {
        let name = if cfg!(windows) {
            "Tailscale"
        } else {
            "tailscale0"
        };
        let parse = |value: &str| -> IpAddr { value.parse().unwrap() };
        let ipv4 = parse("100.84.25.3");
        let ipv6 = parse("fd7a:115c:a1e0::42");
        let second_adapter = if cfg!(windows) {
            "Tailscale 2"
        } else {
            "tailscale1"
        };
        assert_eq!(
            detected_addresses([
                (name, ipv6),
                ("Wi-Fi", parse("100.64.0.17")),
                ("Tailscale Bridge", parse("100.64.0.18")),
                (name, parse("100.115.93.1")),
                (name, parse("fd7a:115c:a1e0::53")),
                (second_adapter, ipv4),
                (name, ipv4),
            ]),
            [ipv4, ipv6]
        );
    }
}
