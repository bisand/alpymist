//! `alpymist-monitor` — the processor, memory and network from the bar.
//!
//! ```text
//! alpymist-monitor [system]          open the processor and memory popup
//! alpymist-monitor network           open the network popup
//! alpymist-monitor system --waybar   a line of JSON for Waybar every two seconds
//! alpymist-monitor network --waybar
//! ```

#![forbid(unsafe_code)]

#[cfg(target_os = "linux")]
mod widget;

use alpymist_monitor::config::Config;
use alpymist_monitor::history::{History, INTERVAL};
use alpymist_monitor::popup::Page;
use alpymist_monitor::{bar, network, system};
use std::os::unix::net::UnixListener;
use std::process::ExitCode;

const USAGE: &str = "\
usage: alpymist-monitor [system | network] [--waybar]

With no option, opens the popup under the bar; run it again to close it.
  system     the processor and memory (the default)
  network    the network
  --waybar   print a line of JSON for a Waybar custom module as things change";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["-h" | "--help"] => {
            println!("{USAGE}");
            Ok(())
        }
        ["-V" | "--version"] => {
            println!("alpymist-monitor {}", env!("CARGO_PKG_VERSION"));
            Ok(())
        }
        [] | ["system"] => {
            alpymist_widget::instance::toggle(Page::System.name(), |l| open(Page::System, l))
        }
        ["network"] => {
            alpymist_widget::instance::toggle(Page::Network.name(), |l| open(Page::Network, l))
        }
        ["system", "--waybar"] => {
            waybar_system();
            Ok(())
        }
        ["network", "--waybar"] => {
            waybar_network();
            Ok(())
        }
        _ => {
            eprintln!(
                "alpymist-monitor: unknown command {}\n\n{USAGE}",
                args.join(" ")
            );
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("alpymist-monitor: {e}");
            ExitCode::FAILURE
        }
    }
}

/// The processor and memory in the bar, sampled every two seconds, the
/// graph kept for the popup to open with.
fn waybar_system() {
    let name = Page::System.name();
    let mut sampler = system::Sampler::new(false);
    let mut state = system::State::with_history(History::load(name));
    alpymist_widget::waybar::follow(
        || {
            state.update(sampler.sample());
            if state.cpu.is_some() {
                state.history.save(name);
            }
            let show = Config::load().system;
            alpymist_widget::waybar::line(
                &bar::system_text(&state, &show),
                &bar::system_summary(&state),
                bar::system_class(&state),
            )
        },
        || std::thread::sleep(INTERVAL),
    );
}

/// The network in the bar, as the processor is.
fn waybar_network() {
    let name = Page::Network.name();
    let mut state = network::State::with_history(History::load(name));
    alpymist_widget::waybar::follow(
        || {
            state.update(network::Sample::now(false));
            if state.rates.is_some() {
                state.history.save(name);
            }
            let show = Config::load().network;
            alpymist_widget::waybar::line(
                &bar::network_text(&state, &show),
                &bar::network_summary(&state),
                bar::network_class(&state),
            )
        },
        || std::thread::sleep(INTERVAL),
    );
}

#[cfg(target_os = "linux")]
fn open(page: Page, listener: Option<UnixListener>) -> Result<bool, String> {
    use alpymist_monitor::kernel;
    use alpymist_monitor::popup::Popup;
    use std::time::Duration;
    use widget::Event;

    let appearance = alpymist_widget::appearance();
    let fonts = alpymist_monitor::view::Fonts::load(&appearance);
    for problem in &fonts.problems {
        eprintln!("alpymist-monitor: font {problem}");
    }
    let (events, channel) = alpymist_widget::host::events::<Event>();

    // The sampler: two samples close together, so the figures are there
    // almost at once, then one every interval while the popup is open.
    {
        let events = events.clone();
        std::thread::spawn(move || {
            let mut sampler = system::Sampler::new(true);
            for n in 0u32.. {
                let event = match page {
                    Page::System => Event::System(sampler.sample()),
                    Page::Network => Event::Network(network::Sample::now(true)),
                };
                if events.send(event).is_err() {
                    return;
                }
                std::thread::sleep(if n == 0 {
                    Duration::from_millis(500)
                } else {
                    INTERVAL
                });
            }
        });
    }

    // The worker: saving what the bar shows.
    let (saves, queue) = std::sync::mpsc::channel::<Config>();
    std::thread::spawn(move || {
        for config in queue {
            if events.send(Event::Saved(config.save())).is_err() {
                return;
            }
        }
    });

    let model = std::fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|t| kernel::parse_model(&t))
        .unwrap_or_default();
    let popup = Popup::new(page, Config::load(), History::load(page.name()), model);
    alpymist_widget::host::run(
        widget::MonitorPopup::new(appearance, fonts, popup, saves),
        &alpymist_widget::host::Options::new(page.name()),
        channel,
        listener,
    )
}

#[cfg(not(target_os = "linux"))]
fn open(_: Page, _: Option<UnixListener>) -> Result<bool, String> {
    Err(
        "the popup draws on a Wayland layer surface, which needs Linux.\n\
         To see it here: cargo run -p alpymist-monitor --example snapshot -- out/"
            .into(),
    )
}
