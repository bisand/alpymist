//! The network: sampled, and what the samples come to.
//!
//! As [`crate::system`]: a [`Sample`] is the kernel's word at one moment,
//! and [`State`] works out from the next how fast things moved.

use crate::history::History;
use crate::net::{self, Gateway, Interface, Kind, Traffic};
use alpymist_wifi::address::Address;
use std::fmt::Write as _;
use std::path::Path;
use std::time::Instant;

/// What the kernel says at one moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Sample {
    /// When.
    pub at: Instant,
    /// Bytes through each interface.
    pub traffic: Vec<Traffic>,
    /// Every interface.
    pub interfaces: Vec<Interface>,
    /// Every address.
    pub addresses: Vec<Address>,
    /// The IPv4 default route.
    pub gateway: Option<Gateway>,
    /// The IPv6 default route.
    pub gateway6: Option<Gateway>,
    /// Name servers.
    pub dns: Vec<String>,
}

impl Sample {
    /// Read it all now. The routes and name servers only when `routes`: the
    /// bar does not show them.
    #[must_use]
    pub fn now(routes: bool) -> Self {
        let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
        Self {
            at: Instant::now(),
            traffic: net::parse_net_dev(&read("/proc/net/dev")),
            interfaces: net::interfaces(Path::new("/sys")),
            addresses: alpymist_wifi::address::all(),
            gateway: if routes {
                net::parse_route(&read("/proc/net/route"))
            } else {
                None
            },
            gateway6: if routes {
                net::parse_route6(&read("/proc/net/ipv6_route"))
            } else {
                None
            },
            dns: if routes {
                net::parse_resolv(&read("/etc/resolv.conf"))
            } else {
                Vec::new()
            },
        }
    }
}

/// An interface as shown: what it is, and its addresses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The interface.
    pub interface: Interface,
    /// Its addresses worth showing, with their prefixes, IPv4 first.
    pub addresses: Vec<String>,
}

impl Link {
    /// `Wired · 1 Gb/s full duplex`, or `Tailscale`.
    #[must_use]
    pub fn describe(&self) -> String {
        let i = &self.interface;
        let mut out = i.kind.label().to_owned();
        if let Some(speed) = i.speed_mbps {
            out.push_str(" · ");
            let _ = if speed >= 1000 && speed % 1000 == 0 {
                write!(out, "{} Gb/s", speed / 1000)
            } else if speed >= 1000 {
                write!(out, "{:.1} Gb/s", f64::from(speed) / 1000.0)
            } else {
                write!(out, "{speed} Mb/s")
            };
            if let Some(d) = &i.duplex {
                out.push(' ');
                out.push_str(d);
                out.push_str(" duplex");
            }
        }
        out
    }
}

/// What the samples come to.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct State {
    /// Bytes a second coming in and going out; `None` until two samples.
    pub rates: Option<(f64, f64)>,
    /// Interfaces that are up and worth showing: cards and tunnels, and
    /// whatever else carries the default route. The default route's first.
    pub links: Vec<Link>,
    /// The IPv4 default route.
    pub gateway: Option<Gateway>,
    /// The IPv6 default route.
    pub gateway6: Option<Gateway>,
    /// Name servers.
    pub dns: Vec<String>,
    /// Down and up, bytes a second, for the graph.
    pub history: History,
    last: Option<Sample>,
}

impl State {
    /// Start from a graph kept elsewhere.
    #[must_use]
    pub fn with_history(history: History) -> Self {
        Self {
            history,
            ..Self::default()
        }
    }

    /// Take a new sample.
    pub fn update(&mut self, sample: Sample) {
        let routed = |i: &Interface| {
            [&sample.gateway, &sample.gateway6]
                .into_iter()
                .flatten()
                .any(|g| g.interface == i.name)
        };
        let mut links: Vec<Link> = sample
            .interfaces
            .iter()
            .filter(|i| i.up && (i.physical || matches!(i.kind, Kind::Tunnel(_)) || routed(i)))
            .map(|i| {
                let mut mine: Vec<&Address> = sample
                    .addresses
                    .iter()
                    .filter(|a| a.index == i.index && net::shown(a))
                    .collect();
                mine.sort_by_key(|a| a.ip.is_ipv6());
                Link {
                    interface: i.clone(),
                    addresses: mine.into_iter().map(net::with_prefix).collect(),
                }
            })
            .collect();
        links.sort_by_key(|l| {
            (
                !routed(&l.interface),
                matches!(l.interface.kind, Kind::Tunnel(_)),
            )
        });
        if let Some(last) = &self.last {
            let counted: Vec<&str> = sample
                .interfaces
                .iter()
                .filter(|i| i.physical)
                .map(|i| i.name.as_str())
                .collect();
            let seconds = sample.at.duration_since(last.at).as_secs_f64();
            let rates = net::rates(&last.traffic, &sample.traffic, &counted, seconds);
            self.rates = Some(rates);
            self.history.push(rates.0, rates.1);
        }
        self.links = links;
        self.gateway.clone_from(&sample.gateway);
        self.gateway6.clone_from(&sample.gateway6);
        self.dns.clone_from(&sample.dns);
        self.last = Some(sample);
    }

    /// Whether anything that is not a tunnel is up: what the bar shows the
    /// icon for.
    #[must_use]
    pub fn connected(&self) -> bool {
        self.links
            .iter()
            .any(|l| !matches!(l.interface.kind, Kind::Tunnel(_)))
    }

    /// Whether a cable is.
    #[must_use]
    pub fn wired(&self) -> bool {
        self.links.iter().any(|l| l.interface.kind == Kind::Wired)
    }

    /// Whether a tunnel is.
    #[must_use]
    pub fn tunnelled(&self) -> bool {
        self.links
            .iter()
            .any(|l| matches!(l.interface.kind, Kind::Tunnel(_)))
    }
}

/// Bytes a second, in a few characters: `1.2 MB/s`, `340 kB/s`, `0 B/s`.
#[must_use]
pub fn rate(bytes: f64) -> String {
    let (n, unit) = scaled(bytes);
    format!("{n} {unit}B/s")
}

/// Bytes a second as the bar shows it: `1.2M`, `340k`, `0`.
#[must_use]
pub fn rate_short(bytes: f64) -> String {
    let (n, unit) = scaled(bytes);
    format!("{n}{unit}")
}

fn scaled(bytes: f64) -> (String, &'static str) {
    let bytes = bytes.max(0.0);
    let (value, unit) = if bytes >= 1e9 {
        (bytes / 1e9, "G")
    } else if bytes >= 1e6 {
        (bytes / 1e6, "M")
    } else if bytes >= 1e3 {
        (bytes / 1e3, "k")
    } else {
        (bytes, "")
    };
    // Two figures where there is room for one decimal, none after that.
    let n = if value < 10.0 && !unit.is_empty() {
        format!("{value:.1}")
    } else {
        format!("{value:.0}")
    };
    (n, unit)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::{Sample, State, rate, rate_short};
    use crate::net::{Gateway, Interface, Kind, Traffic};
    use alpymist_wifi::address::Address;
    use std::time::{Duration, Instant};

    fn interface(name: &str, index: u32, kind: Kind, physical: bool) -> Interface {
        Interface {
            name: name.into(),
            index,
            kind,
            physical,
            up: true,
            speed_mbps: (kind == Kind::Wired).then_some(1000),
            duplex: (kind == Kind::Wired).then(|| "full".into()),
        }
    }

    fn address(index: u32, ip: &str, prefix: u8, scope: u8) -> Address {
        Address {
            index,
            ip: ip.parse().unwrap(),
            prefix,
            scope,
        }
    }

    /// A wired machine on Tailscale with a docker bridge, two seconds apart.
    pub(crate) fn two() -> (Sample, Sample) {
        let at = Instant::now();
        let a = Sample {
            at,
            traffic: vec![
                Traffic {
                    name: "enp0s3".into(),
                    rx: 1_000_000,
                    tx: 50_000,
                },
                Traffic {
                    name: "tailscale0".into(),
                    rx: 0,
                    tx: 0,
                },
            ],
            interfaces: vec![
                interface("docker0", 4, Kind::Other, false),
                interface("enp0s3", 2, Kind::Wired, true),
                interface("tailscale0", 3, Kind::Tunnel("Tailscale"), false),
            ],
            addresses: vec![
                address(2, "fe80::a00:27ff:fe4e:66a1", 64, 253),
                address(2, "2a01:799:1::5", 64, 0),
                address(2, "192.168.1.5", 24, 0),
                address(3, "100.101.102.103", 32, 0),
                address(4, "172.17.0.1", 16, 0),
            ],
            gateway: Some(Gateway {
                interface: "enp0s3".into(),
                via: Some("192.168.1.1".parse().unwrap()),
            }),
            gateway6: None,
            dns: vec!["192.168.1.1".into()],
        };
        let mut b = a.clone();
        b.at = at + Duration::from_secs(2);
        b.traffic[0].rx += 3_000_000;
        b.traffic[0].tx += 100_000;
        b.traffic[1].rx += 999_999;
        (a, b)
    }

    #[test]
    fn the_cards_traffic_counts_and_the_tunnels_does_not() {
        let (a, b) = two();
        let mut s = State::default();
        s.update(a);
        assert_eq!(s.rates, None);
        s.update(b);
        let (down, up) = s.rates.unwrap();
        assert!((down - 1_500_000.0).abs() < 1.0);
        assert!((up - 50_000.0).abs() < 1.0);
        assert_eq!(s.history.first.len(), 1);
    }

    #[test]
    fn links_are_the_card_then_the_tunnel_with_their_addresses() {
        let (a, _) = two();
        let mut s = State::default();
        s.update(a);
        let names: Vec<&str> = s.links.iter().map(|l| l.interface.name.as_str()).collect();
        assert_eq!(names, ["enp0s3", "tailscale0"], "no docker bridge");
        assert_eq!(s.links[0].addresses, ["192.168.1.5/24", "2a01:799:1::5/64"]);
        assert_eq!(s.links[0].describe(), "Wired · 1 Gb/s full duplex");
        assert_eq!(s.links[1].describe(), "Tailscale");
        assert!(s.connected() && s.wired() && s.tunnelled());
    }

    #[test]
    fn a_tunnel_alone_is_not_connected() {
        let (mut a, _) = two();
        a.interfaces.retain(|i| i.name == "tailscale0");
        let mut s = State::default();
        s.update(a);
        assert!(!s.connected());
    }

    #[test]
    fn rates_are_short() {
        assert_eq!(rate(0.0), "0 B/s");
        assert_eq!(rate(1_234_567.0), "1.2 MB/s");
        assert_eq!(rate(340_400.0), "340 kB/s");
        assert_eq!(rate_short(56_000.0), "56k");
        assert_eq!(rate_short(-5.0), "0");
        assert_eq!(rate_short(2.5e9), "2.5G");
    }
}
