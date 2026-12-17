//! What the kernel says about the network: interfaces, traffic, routes, and
//! the name servers asked.
//!
//! Interfaces come from `/sys/class/net`, traffic from `/proc/net/dev`, the
//! default routes from `/proc/net/route` and `/proc/net/ipv6_route`, name
//! servers from `/etc/resolv.conf`, and addresses from the kernel over
//! netlink, as the Wi-Fi popup has them. A MAC address is never read.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;

/// Bytes through one interface since it came up.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Traffic {
    /// The interface.
    pub name: String,
    /// Received.
    pub rx: u64,
    /// Sent.
    pub tx: u64,
}

/// `/proc/net/dev`.
#[must_use]
pub fn parse_net_dev(text: &str) -> Vec<Traffic> {
    text.lines()
        .skip(2)
        .filter_map(|l| {
            let (name, rest) = l.split_once(':')?;
            let fields: Vec<u64> = rest
                .split_whitespace()
                .map(|f| f.parse().unwrap_or(0))
                .collect();
            Some(Traffic {
                name: name.trim().to_owned(),
                rx: *fields.first()?,
                tx: *fields.get(8)?,
            })
        })
        .collect()
}

/// Bytes a second down and up through the interfaces named in `counted`,
/// between two readings `seconds` apart. An interface that went away or
/// started again counts nothing.
#[must_use]
pub fn rates(before: &[Traffic], after: &[Traffic], counted: &[&str], seconds: f64) -> (f64, f64) {
    if seconds <= 0.0 {
        return (0.0, 0.0);
    }
    let (mut down, mut up) = (0u64, 0u64);
    for now in after.iter().filter(|t| counted.contains(&t.name.as_str())) {
        if let Some(then) = before.iter().find(|t| t.name == now.name) {
            down += now.rx.saturating_sub(then.rx);
            up += now.tx.saturating_sub(then.tx);
        }
    }
    #[allow(clippy::cast_precision_loss)]
    let r = (down as f64 / seconds, up as f64 / seconds);
    r
}

/// What sort of interface one is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A cable.
    Wired,
    /// Wi-Fi.
    Wireless,
    /// A tunnel, named: a VPN of one kind or another.
    Tunnel(&'static str),
    /// A bridge, a virtual cable, something else.
    Other,
}

impl Kind {
    /// The name shown.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Wired => "Wired",
            Self::Wireless => "Wi-Fi",
            Self::Tunnel(name) => name,
            Self::Other => "Network",
        }
    }
}

/// One network interface.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Interface {
    /// Its name, `enp0s3`.
    pub name: String,
    /// Its index, which addresses are known by.
    pub index: u32,
    /// What it is.
    pub kind: Kind,
    /// A piece of hardware, or a virtual machine's: its traffic is the
    /// machine's, where a tunnel's is counted again on the card under it.
    pub physical: bool,
    /// Up and connected.
    pub up: bool,
    /// The link's speed, for a cable.
    pub speed_mbps: Option<u32>,
    /// `full` or `half`, for a cable.
    pub duplex: Option<String>,
}

/// From `linux/if.h`.
const IFF_UP: u32 = 0x1;
/// From `linux/if_arp.h`: a loopback, and an interface with no link layer,
/// which is what a tunnel is.
const ARPHRD_LOOPBACK: u32 = 772;
const ARPHRD_NONE: u32 = 65534;

/// Every interface under `sys/class/net` but loopback, by name.
#[must_use]
pub fn interfaces(sys: &Path) -> Vec<Interface> {
    let Ok(dir) = std::fs::read_dir(sys.join("class/net")) else {
        return Vec::new();
    };
    let mut out: Vec<Interface> = dir
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_str()?.to_owned();
            interface(&e.path(), name)
        })
        .collect();
    out.sort_by(|a, b| a.name.cmp(&b.name));
    out
}

fn interface(dir: &Path, name: String) -> Option<Interface> {
    let read = |file: &str| {
        std::fs::read_to_string(dir.join(file))
            .map(|s| s.trim().to_owned())
            .unwrap_or_default()
    };
    let number = |file: &str| {
        let text = read(file);
        let text = text.trim_start_matches("0x");
        u32::from_str_radix(text, if file == "flags" { 16 } else { 10 }).ok()
    };
    let kind_number = number("type").unwrap_or(0);
    if kind_number == ARPHRD_LOOPBACK {
        return None;
    }
    let physical = dir.join("device").exists();
    let kind = if dir.join("wireless").exists() || dir.join("phy80211").exists() {
        Kind::Wireless
    } else if name.starts_with("tailscale") {
        Kind::Tunnel("Tailscale")
    } else if name.starts_with("wg") || read("uevent").contains("DEVTYPE=wireguard") {
        Kind::Tunnel("WireGuard")
    } else if dir.join("tun_flags").exists() || kind_number == ARPHRD_NONE {
        Kind::Tunnel("VPN")
    } else if physical {
        Kind::Wired
    } else {
        Kind::Other
    };
    // A tunnel's state is often "unknown": it has no carrier to lose.
    let up = number("flags").is_some_and(|f| f & IFF_UP != 0)
        && match read("operstate").as_str() {
            "up" => true,
            "unknown" => matches!(kind, Kind::Tunnel(_)),
            _ => false,
        };
    let wired = kind == Kind::Wired && up;
    Some(Interface {
        index: number("ifindex").unwrap_or(0),
        kind,
        physical,
        up,
        // An unknown speed reads -1, or fails to read.
        speed_mbps: wired
            .then(|| read("speed").parse::<i64>().ok())
            .flatten()
            .and_then(|s| u32::try_from(s).ok())
            .filter(|s| *s > 0),
        duplex: wired
            .then(|| read("duplex"))
            .filter(|d| d == "full" || d == "half"),
        name,
    })
}

/// A default route: which interface, and through what.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gateway {
    /// The interface.
    pub interface: String,
    /// The router, or none on a link with no router: a tunnel.
    pub via: Option<IpAddr>,
}

/// The IPv4 default route with the lowest metric, from `/proc/net/route`.
#[must_use]
pub fn parse_route(text: &str) -> Option<Gateway> {
    text.lines()
        .skip(1)
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            // Iface Destination Gateway Flags RefCnt Use Metric Mask
            let hex = |i: usize| u32::from_str_radix(f.get(i)?, 16).ok();
            let flags = hex(3)?;
            // RTF_UP
            if hex(1)? != 0 || hex(7)? != 0 || flags & 1 == 0 {
                return None;
            }
            let via = hex(2)?;
            // The kernel prints the address as it lies in memory.
            let via = (via != 0).then(|| IpAddr::V4(Ipv4Addr::from(via.to_ne_bytes())));
            let metric: u32 = f.get(6)?.parse().ok()?;
            Some((
                metric,
                Gateway {
                    interface: (*f.first()?).to_owned(),
                    via,
                },
            ))
        })
        .min_by_key(|(metric, _)| *metric)
        .map(|(_, g)| g)
}

/// The IPv6 default route with the lowest metric, from
/// `/proc/net/ipv6_route`.
#[must_use]
pub fn parse_route6(text: &str) -> Option<Gateway> {
    text.lines()
        .filter_map(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            // dest prefix src prefix next-hop metric refcnt use flags iface
            let interface = *f.get(9)?;
            if f.first()?.bytes().any(|b| b != b'0') || *f.get(1)? != "00" || interface == "lo" {
                return None;
            }
            let hop = u128::from_str_radix(f.get(4)?, 16).ok()?;
            let metric = u32::from_str_radix(f.get(5)?, 16).ok()?;
            let via = (hop != 0).then(|| IpAddr::V6(Ipv6Addr::from(hop)));
            Some((
                metric,
                Gateway {
                    interface: interface.to_owned(),
                    via,
                },
            ))
        })
        .min_by_key(|(metric, _)| *metric)
        .map(|(_, g)| g)
}

/// The name servers in `/etc/resolv.conf`.
#[must_use]
pub fn parse_resolv(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| {
            let mut words = l.split_whitespace();
            (words.next()? == "nameserver").then(|| words.next().map(str::to_owned))?
        })
        .collect()
}

/// An address and its prefix, `192.168.1.5/24`; an IPv6 one shortened as
/// usual.
#[must_use]
pub fn with_prefix(a: &alpymist_wifi::address::Address) -> String {
    format!("{}/{}", a.ip, a.prefix)
}

/// Whether an address is worth showing: not loopback, and not an IPv6
/// address only good on the link, which every interface has.
#[must_use]
pub fn shown(a: &alpymist_wifi::address::Address) -> bool {
    const LINK: u8 = 253;
    const HOST: u8 = 254;
    a.scope != LINK && a.scope != HOST
}

#[cfg(test)]
mod tests {
    use super::*;

    const DEV: &str = "\
Inter-|   Receive                                                |  Transmit
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed
    lo:   12000      100    0    0    0     0          0         0    12000     100    0    0    0     0       0          0
enp0s3: 5000000    4000    0    0    0     0          0         0   200000    1500    0    0    0     0       0          0
tailscale0:  1000  10 0 0 0 0 0 0  900 9 0 0 0 0 0 0
";

    #[test]
    fn traffic_is_bytes_in_and_out() {
        let t = parse_net_dev(DEV);
        assert_eq!(t.len(), 3);
        assert_eq!(t[1].name, "enp0s3");
        assert_eq!((t[1].rx, t[1].tx), (5_000_000, 200_000));
        assert_eq!(t[2].name, "tailscale0");
        assert_eq!(t[2].tx, 900);
    }

    #[test]
    fn rates_count_only_the_cards_and_never_backwards() {
        let before = parse_net_dev(DEV);
        let mut after = before.clone();
        after[1].rx += 2_000_000;
        after[1].tx += 100_000;
        after[2].rx += 5_000_000;
        let (down, up) = rates(&before, &after, &["enp0s3"], 2.0);
        assert!((down - 1_000_000.0).abs() < 1e-6);
        assert!((up - 50_000.0).abs() < 1e-6);
        // Counters that started again.
        let (down, _) = rates(&after, &before, &["enp0s3"], 2.0);
        assert!(down.abs() < f64::EPSILON);
        assert_eq!(rates(&before, &after, &["enp0s3"], 0.0), (0.0, 0.0));
    }

    const ROUTE: &str = "\
Iface\tDestination\tGateway \tFlags\tRefCnt\tUse\tMetric\tMask\t\tMTU\tWindow\tIRTT
wlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\t0\t0\t0
enp0s3\t00000000\t0102A8C0\t0003\t0\t0\t100\t00000000\t0\t0\t0
enp0s3\t0002A8C0\t00000000\t0001\t0\t0\t100\t00FFFFFF\t0\t0\t0
";

    #[test]
    fn the_default_route_is_the_cheapest() {
        let g = parse_route(ROUTE).unwrap();
        assert_eq!(g.interface, "enp0s3");
        #[cfg(target_endian = "little")]
        assert_eq!(g.via, Some(IpAddr::V4(Ipv4Addr::new(192, 168, 2, 1))));
        assert_eq!(parse_route("Iface\tDestination\n"), None);
    }

    #[test]
    fn the_ipv6_default_route_and_its_router() {
        let text = "\
00000000000000000000000000000000 00 00000000000000000000000000000000 00 fe800000000000000000000000000001 00000400 00000001 00000000 00450003 enp0s3
fd7a115ca1e0b1a20000000000000000 40 00000000000000000000000000000000 00 00000000000000000000000000000000 00000100 00000001 00000000 00000001 tailscale0
00000000000000000000000000000000 00 00000000000000000000000000000000 00 00000000000000000000000000000000 ffffffff 00000001 00000000 00200200 lo
";
        let g = parse_route6(text).unwrap();
        assert_eq!(g.interface, "enp0s3");
        assert_eq!(g.via, Some("fe80::1".parse().unwrap()));
        assert_eq!(parse_route6(""), None);
    }

    #[test]
    fn name_servers_are_the_nameserver_lines() {
        let text = "# Generated\nsearch tarsier-bull.ts.net\nnameserver 100.100.100.100\n\
                    nameserver  192.168.1.1 # router\noptions edns0\nnameserver\n";
        assert_eq!(parse_resolv(text), ["100.100.100.100", "192.168.1.1"]);
    }

    fn net(name: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let root = std::env::temp_dir().join(format!("alpymist-net-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        for (path, text) in files {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, text).unwrap();
        }
        root
    }

    #[test]
    fn interfaces_are_told_apart() {
        let sys = net(
            "kinds",
            &[
                ("class/net/lo/type", "772\n"),
                ("class/net/enp0s3/type", "1\n"),
                ("class/net/enp0s3/device/vendor", "0x8086\n"),
                ("class/net/enp0s3/flags", "0x1003\n"),
                ("class/net/enp0s3/operstate", "up\n"),
                ("class/net/enp0s3/ifindex", "2\n"),
                ("class/net/enp0s3/speed", "1000\n"),
                ("class/net/enp0s3/duplex", "full\n"),
                ("class/net/wlan0/type", "1\n"),
                ("class/net/wlan0/device/vendor", "0x8086\n"),
                ("class/net/wlan0/wireless/x", ""),
                ("class/net/wlan0/flags", "0x1003\n"),
                ("class/net/wlan0/operstate", "dormant\n"),
                ("class/net/tailscale0/type", "65534\n"),
                ("class/net/tailscale0/tun_flags", "0x1001\n"),
                ("class/net/tailscale0/flags", "0x10d1\n"),
                ("class/net/tailscale0/operstate", "unknown\n"),
                ("class/net/docker0/type", "1\n"),
                ("class/net/docker0/flags", "0x1003\n"),
                ("class/net/docker0/operstate", "down\n"),
                ("class/net/eth1/type", "1\n"),
                ("class/net/eth1/device/vendor", "0x10ec\n"),
                ("class/net/eth1/flags", "0x1003\n"),
                ("class/net/eth1/operstate", "down\n"),
                ("class/net/eth1/speed", "-1\n"),
            ],
        );
        let all = interfaces(&sys);
        let names: Vec<&str> = all.iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["docker0", "enp0s3", "eth1", "tailscale0", "wlan0"]);
        let by = |n: &str| all.iter().find(|i| i.name == n).unwrap();
        let wired = by("enp0s3");
        assert_eq!((wired.kind, wired.up, wired.index), (Kind::Wired, true, 2));
        assert_eq!(wired.speed_mbps, Some(1000));
        assert_eq!(wired.duplex.as_deref(), Some("full"));
        assert!(wired.physical);
        assert_eq!(by("wlan0").kind, Kind::Wireless);
        assert!(!by("wlan0").up, "not yet joined");
        let tunnel = by("tailscale0");
        assert_eq!(tunnel.kind, Kind::Tunnel("Tailscale"));
        assert!(tunnel.up && !tunnel.physical);
        assert_eq!(by("docker0").kind, Kind::Other);
        let unplugged = by("eth1");
        assert!(!unplugged.up);
        assert_eq!(unplugged.speed_mbps, None);
        std::fs::remove_dir_all(sys).unwrap();
    }

    #[test]
    fn link_local_addresses_are_not_shown() {
        use alpymist_wifi::address::Address;
        let a = |ip: &str, scope| Address {
            index: 2,
            ip: ip.parse().unwrap(),
            prefix: 64,
            scope,
        };
        assert!(shown(&a("2a01:799::1", 0)));
        assert!(!shown(&a("fe80::1", 253)));
        assert!(!shown(&a("127.0.0.1", 254)));
        assert_eq!(with_prefix(&a("192.168.1.5", 0)), "192.168.1.5/64");
    }
}
