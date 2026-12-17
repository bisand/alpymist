//! The bar's two modules: the processor and memory, and the network.
//!
//! Each is a Waybar custom module run as `alpymist-monitor system --waybar`
//! or `… network --waybar`: icons, and beside them whatever the popup's "Show
//! in the bar" boxes say. Here is what goes in the line; printing it is the
//! binary's.

use crate::config;
use crate::network;
use crate::system;
use std::fmt::Write as _;

/// The processor, from Nerd Font's Material Design set.
pub const CPU: &str = "\u{f035b}";
/// Memory.
pub const MEMORY: &str = "\u{f061a}";
/// A cable.
pub const ETHERNET: &str = "\u{f0200}";
/// A network that is not a cable.
pub const NETWORK: &str = "\u{f0317}";
/// A thermometer.
pub const THERMOMETER: &str = "\u{f050f}";

/// At or over this, the processor or memory is busy enough to colour.
pub const WARNING: f32 = 0.9;
/// At or over this, memory is nearly out.
pub const CRITICAL: f32 = 0.95;

/// A whole percentage of a fraction.
#[must_use]
pub fn percent(fraction: f32) -> String {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let p = (fraction.clamp(0.0, 1.0) * 100.0).round() as u32;
    format!("{p}%")
}

/// Bytes, as memory is spoken of: `3.9 GB`, `850 MB`.
#[must_use]
pub fn bytes(n: u64) -> String {
    #[allow(clippy::cast_precision_loss)]
    let n = n as f64;
    if n >= 1e9 {
        format!("{:.1} GB", n / 1e9)
    } else {
        format!("{:.0} MB", n / 1e6)
    }
}

/// What goes in the processor and memory module.
#[must_use]
pub fn system_text(state: &system::State, show: &config::System) -> String {
    let mut out = CPU.to_owned();
    if show.processor
        && let Some(cpu) = state.cpu
    {
        let _ = write!(out, " {}", percent(cpu));
    }
    if show.temperature
        && let Some(t) = state.temperature
    {
        let _ = write!(out, " {t:.0}°");
    }
    let _ = write!(out, "  {MEMORY}");
    if show.memory && state.memory.total > 0 {
        let _ = write!(out, " {}", percent(state.memory.fraction()));
    }
    out
}

/// A class for the stylesheet.
#[must_use]
pub fn system_class(state: &system::State) -> &'static str {
    let memory = state.memory.fraction();
    if memory >= CRITICAL {
        "critical"
    } else if memory >= WARNING || state.cpu.is_some_and(|c| c >= WARNING) {
        "warning"
    } else {
        "normal"
    }
}

/// A few lines: the tooltip.
#[must_use]
pub fn system_summary(state: &system::State) -> String {
    let mut out = match state.cpu {
        Some(cpu) => format!("Processor {}", percent(cpu)),
        None => "Processor".to_owned(),
    };
    if let Some(t) = state.temperature {
        let _ = write!(out, " · {t:.0} °C");
    }
    let m = &state.memory;
    if m.total > 0 {
        let _ = write!(
            out,
            "\nMemory {} · {} of {}",
            percent(m.fraction()),
            bytes(m.used()),
            bytes(m.total)
        );
    }
    if m.swap_total > 0 {
        let _ = write!(
            out,
            "\nSwap {} of {}",
            bytes(m.swap_used()),
            bytes(m.swap_total)
        );
    }
    out
}

/// What goes in the network module: nothing, which hides it, when only a
/// tunnel or nothing at all is up.
#[must_use]
pub fn network_text(state: &network::State, show: &config::Network) -> String {
    if !state.connected() {
        return String::new();
    }
    let mut out = if state.wired() { ETHERNET } else { NETWORK }.to_owned();
    if let Some((down, up)) = state.rates {
        if show.download {
            let _ = write!(out, " ↓{}", network::rate_short(down));
        }
        if show.upload {
            let _ = write!(out, " ↑{}", network::rate_short(up));
        }
    }
    out
}

/// A class for the stylesheet.
#[must_use]
pub fn network_class(state: &network::State) -> &'static str {
    if !state.connected() {
        "disconnected"
    } else if state.tunnelled() {
        "vpn"
    } else {
        "connected"
    }
}

/// The tooltip: each link and its addresses, and the traffic.
#[must_use]
pub fn network_summary(state: &network::State) -> String {
    let mut lines = Vec::new();
    for link in &state.links {
        lines.push(format!("{} · {}", link.describe(), link.interface.name));
        for a in &link.addresses {
            lines.push(format!("    {a}"));
        }
    }
    if lines.is_empty() {
        lines.push("Not connected".into());
    }
    if let Some((down, up)) = state.rates {
        lines.push(format!(
            "↓ {}   ↑ {}",
            network::rate(down),
            network::rate(up)
        ));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system() -> system::State {
        let (a, b) = system::tests::two();
        let mut s = system::State::default();
        s.update(a);
        s.update(b);
        s
    }

    #[test]
    fn the_icons_alone_unless_chosen() {
        let s = system();
        assert_eq!(
            system_text(&s, &config::System::default()),
            format!("{CPU}  {MEMORY}")
        );
        let all = config::System {
            processor: true,
            temperature: true,
            memory: true,
        };
        assert_eq!(
            system_text(&s, &all),
            format!("{CPU} 30% 51°  {MEMORY} 40%")
        );
        assert_eq!(system_class(&s), "normal");
        assert_eq!(
            system_summary(&s),
            "Processor 30% · 51 °C\nMemory 40% · 1.6 GB of 4.0 GB\nSwap 100 MB of 2.0 GB"
        );
    }

    #[test]
    fn memory_nearly_out_is_critical() {
        let mut s = system();
        s.memory.available = s.memory.total / 50;
        assert_eq!(system_class(&s), "critical");
        s.memory.available = s.memory.total / 2;
        s.cpu = Some(0.95);
        assert_eq!(system_class(&s), "warning");
    }

    #[test]
    fn the_network_shows_its_cable_and_the_rates_chosen() {
        let (a, b) = network::tests::two();
        let mut s = network::State::default();
        s.update(a);
        s.update(b);
        let none = config::Network::default();
        assert_eq!(network_text(&s, &none), ETHERNET);
        let both = config::Network {
            download: true,
            upload: true,
        };
        assert_eq!(network_text(&s, &both), format!("{ETHERNET} ↓1.5M ↑50k"));
        assert_eq!(network_class(&s), "vpn");
        let tip = network_summary(&s);
        assert!(
            tip.starts_with("Wired · 1 Gb/s full duplex · enp0s3\n    192.168.1.5/24"),
            "{tip}"
        );
        assert!(
            tip.contains("Tailscale · tailscale0\n    100.101.102.103/32"),
            "{tip}"
        );
        assert!(tip.ends_with("↓ 1.5 MB/s   ↑ 50 kB/s"), "{tip}");
    }

    #[test]
    fn nothing_connected_hides_the_module() {
        let s = network::State::default();
        assert_eq!(network_text(&s, &config::Network::default()), "");
        assert_eq!(network_class(&s), "disconnected");
        assert_eq!(percent(1.7), "100%");
        assert_eq!(bytes(850_000_000), "850 MB");
    }
}
