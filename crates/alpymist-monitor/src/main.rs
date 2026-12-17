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
use std::time::{Duration, Instant};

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

/// What the bar's module prints, and when.
///
/// Waybar lays the bar out again for every line it reads, and the tooltip's
/// figures change at every sample. So what shows on the bar — the text and
/// its colour — goes out at once, and a line whose only change is the
/// tooltip waits until the last is [`TOOLTIP_EVERY`] old.
struct Printer {
    text: String,
    class: &'static str,
    line: String,
    at: Instant,
    error: Option<String>,
}

/// How stale a tooltip may get.
const TOOLTIP_EVERY: Duration = Duration::from_secs(10);

impl Printer {
    fn new() -> Self {
        Self {
            text: String::new(),
            class: "",
            line: String::new(),
            at: Instant::now(),
            error: None,
        }
    }

    /// What the popups chose to show; a file that does not parse is said
    /// once, not at every sample.
    fn config(&mut self) -> Config {
        match Config::read() {
            Ok(c) => {
                self.error = None;
                c
            }
            Err(e) => {
                if self.error.as_ref() != Some(&e) {
                    eprintln!("alpymist-monitor: {e}");
                }
                self.error = Some(e);
                Config::default()
            }
        }
    }

    /// The line for Waybar: the new one, or the last if only its tooltip
    /// changed and that recently.
    fn line(&mut self, text: String, tooltip: &str, class: &'static str) -> String {
        if text != self.text || class != self.class || self.at.elapsed() >= TOOLTIP_EVERY {
            self.line = alpymist_widget::waybar::line(&text, tooltip, class);
            self.text = text;
            self.class = class;
            self.at = Instant::now();
        }
        self.line.clone()
    }
}

/// The processor and memory in the bar, sampled every two seconds, the
/// graph kept for the popup to open with.
fn waybar_system() {
    let name = Page::System.name();
    let mut sampler = system::Sampler::new(false);
    let mut state = system::State::with_history(History::load(name));
    let mut printer = Printer::new();
    alpymist_widget::waybar::follow(
        || {
            state.update(sampler.sample());
            if state.cpu.is_some() {
                state.history.save(name);
            }
            let show = printer.config().system;
            printer.line(
                bar::system_text(&state, &show),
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
    let mut printer = Printer::new();
    alpymist_widget::waybar::follow(
        || {
            state.update(network::Sample::now());
            if state.rates.is_some() {
                state.history.save(name);
            }
            let show = printer.config().network;
            printer.line(
                bar::network_text(&state, &show),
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
            let mut sampler = (page == Page::System).then(|| system::Sampler::new(true));
            for n in 0u32.. {
                let event = match &mut sampler {
                    Some(sampler) => Event::System(sampler.sample()),
                    None => Event::Network(network::Sample::now()),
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

#[cfg(test)]
mod tests {
    use super::Printer;

    #[test]
    fn a_tooltip_alone_waits_and_what_the_bar_shows_does_not() {
        let mut p = Printer::new();
        let first = p.line("a".into(), "1%", "normal");
        assert!(first.contains("1%"));
        assert_eq!(
            p.line("a".into(), "2%", "normal"),
            first,
            "the tooltip waits"
        );
        assert!(p.line("a".into(), "3%", "warning").contains("3%"));
        assert!(p.line("b".into(), "4%", "warning").contains("4%"));
    }
}
