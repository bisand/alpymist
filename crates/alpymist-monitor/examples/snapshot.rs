//! Render the popups offscreen to PNGs, for review without a Wayland session.
//!
//! `cargo run -p alpymist-monitor --example snapshot -- outdir [scale]`
//!
//! Drives the real [`Popup`] and [`view::paint`] over made-up samples. Point
//! `ALPYMIST_MENU_FONT` and `ALPYMIST_MENU_ICON_FONT` at local copies of Fira
//! Sans and Symbols Nerd Font to preview with the real faces.

#![allow(clippy::many_single_char_names)]

use alpymist_monitor::config::Config;
use alpymist_monitor::history::History;
use alpymist_monitor::kernel::{CpuTimes, Memory, Process};
use alpymist_monitor::net::{Gateway, Interface, Kind, Traffic};
use alpymist_monitor::popup::{Page, Popup, Show, Sort, Target};
use alpymist_monitor::view::{self, Fonts, Layout};
use alpymist_monitor::{network, system};
use alpymist_widget::{Appearance, Key};
use alpymist_wifi::address::Address;
use denise::{BufferAge, Frame, PixelFormat};
use std::time::{Duration, Instant};

/// A wave, for graphs that look like something happened.
fn wave(i: usize, scale: f64) -> f64 {
    #[allow(clippy::cast_precision_loss)]
    let x = i as f64;
    scale * (0.5 + 0.35 * (x / 6.0).sin() + 0.15 * (x / 1.7).cos())
}

fn system_popup() -> Popup {
    let mut history = History::default();
    for i in 0..60 {
        history.push(wave(i, 0.6), 0.42 + wave(i, 0.03));
    }
    let mut p = Popup::new(
        Page::System,
        Config::default(),
        history,
        "Intel Atom x5-Z8350".into(),
    );
    let memory = Memory {
        total: 3_900_000_000,
        available: 2_250_000_000,
        cache: 1_380_000_000,
        swap_total: 1_950_000_000,
        swap_free: 1_850_000_000,
    };
    let process = |pid, name: &str, ticks, rss_pages| Process {
        pid,
        name: name.into(),
        ticks,
        rss_pages,
    };
    let names = [
        ("firefox", 60_000),
        ("Hyprland", 30_000),
        ("waybar", 9000),
        ("alpymist-monitor", 2000),
        ("foot", 6000),
        ("pipewire", 4000),
    ];
    let sample = |n: u64| system::Sample {
        cpus: (0..5)
            .map(|c| CpuTimes {
                busy: n * if c == 0 { 160 } else { c * 20 + 5 },
                total: n * if c == 0 { 400 } else { 100 },
            })
            .collect(),
        memory,
        processes: names
            .iter()
            .enumerate()
            .map(|(i, (name, rss))| {
                let i = u32::try_from(i).unwrap();
                process(100 + i, name, n * u64::from(6 - i) * 4, *rss)
            })
            .collect(),
        temperature: Some(52.0),
        mhz: Some(1440),
        page_size: 4096,
    };
    p.system(sample(1));
    p.system(sample(2));
    p
}

fn network_popup(wired: bool) -> Popup {
    let mut history = History::default();
    for i in 0..60 {
        history.push(wave(i, 2_400_000.0), wave(i + 20, 300_000.0));
    }
    let mut p = Popup::new(Page::Network, Config::default(), history, String::new());
    let (name, kind) = if wired {
        ("enp0s31f6", Kind::Wired)
    } else {
        ("wlan0", Kind::Wireless)
    };
    let interface = |name: &str, index, kind, physical| Interface {
        name: String::from(name),
        index,
        kind,
        physical,
        up: true,
        speed_mbps: (kind == Kind::Wired).then_some(1000),
        duplex: (kind == Kind::Wired).then(|| "full".into()),
    };
    let address = |index, ip: &str, prefix| Address {
        index,
        ip: ip.parse().unwrap(),
        prefix,
        scope: 0,
    };
    let at = Instant::now();
    let sample = |at, rx, tx| network::Sample {
        at,
        traffic: vec![Traffic {
            name: name.into(),
            rx,
            tx,
        }],
        interfaces: vec![
            interface(name, 2, kind, true),
            interface("tailscale0", 3, Kind::Tunnel("Tailscale"), false),
        ],
        addresses: vec![
            address(2, "192.168.174.81", 24),
            address(2, "2a01:799:1b4e:7a00:3e7d:a3ff:fe11:2b4c", 64),
            address(3, "100.101.102.103", 32),
            address(3, "fd7a:115c:a1e0::1a01:6667", 128),
        ],
        gateway: Some(Gateway {
            interface: name.into(),
            via: Some("192.168.174.1".parse().unwrap()),
        }),
        gateway6: Some(Gateway {
            interface: name.into(),
            via: Some("fe80::1".parse().unwrap()),
        }),
        dns: vec!["100.100.100.100".into(), "192.168.174.1".into()],
    };
    p.network(sample(at, 1_000_000, 50_000));
    p.network(sample(at + Duration::from_secs(2), 4_200_000, 210_000));
    p
}

fn main() {
    let mut args = std::env::args().skip(1);
    let dir = args.next().unwrap_or_else(|| ".".into());
    let scale: u32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1);
    std::fs::create_dir_all(&dir).expect("create output directory");

    let mut appearance = Appearance::default();
    if let Ok(font) = std::env::var("ALPYMIST_MENU_FONT") {
        appearance.font = font;
    }
    if let Ok(font) = std::env::var("ALPYMIST_MENU_ICON_FONT") {
        appearance.icon_font = font;
    }
    let mut fonts = Fonts::load(&appearance);
    for p in &fonts.problems {
        eprintln!("font: {p}");
    }

    let mut scenes: Vec<(&str, Popup)> = Vec::new();
    let mut p = system_popup();
    p.hover_over(Some(Target::Sort(Sort::Memory)));
    scenes.push(("system", p));
    let mut p = system_popup();
    p.click(Target::Sort(Sort::Memory));
    p.click(Target::Show(Show::Processor));
    p.key(Key::Tab);
    scenes.push(("system-memory-focus", p));
    scenes.push(("network-wired", network_popup(true)));
    let mut p = network_popup(false);
    p.click(Target::Show(Show::Download));
    scenes.push(("network-wifi", p));

    for (name, popup) in scenes {
        let layout = Layout::new(&appearance, &popup, scale);
        let (w, h) = (layout.size.width, layout.size.height);
        let mut pixels = vec![0u32; (w * h) as usize];
        let mut frame = Frame::new(
            &mut pixels,
            layout.size,
            w,
            PixelFormat::Argb8888,
            BufferAge::Undefined,
        )
        .unwrap();
        view::paint(&mut frame, &layout, &appearance, &mut fonts, &popup);
        eprintln!("{name}: {w}x{h}");

        let mut rgb = Vec::with_capacity((w * h * 3) as usize);
        for px in pixels {
            let a = px >> 24;
            for shift in [16, 8, 0] {
                let c = (px >> shift) & 0xFF;
                rgb.push(u8::try_from(c + (0x50 * (255 - a)) / 255).unwrap_or(255));
            }
        }
        let path = format!("{dir}/{name}.png");
        let file = std::fs::File::create(&path).expect("create png");
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), w, h);
        enc.set_color(png::ColorType::Rgb);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().unwrap().write_image_data(&rgb).unwrap();
    }
}
