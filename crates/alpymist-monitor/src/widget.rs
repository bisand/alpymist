//! The popup as a widget: what the host sees of it.

use alpymist_monitor::config::Config;
use alpymist_monitor::popup::{Outcome, Popup};
use alpymist_monitor::view::{self, Fonts, Layout};
use alpymist_monitor::{network, system};
use alpymist_widget::{Appearance, Key, Outcome as AnyOutcome, Widget};
use denise::Frame;
use denise::geom::{Point, Size};
use std::sync::mpsc::Sender;

/// What the sampler and worker send.
pub enum Event {
    /// The processor and memory.
    System(system::Sample),
    /// The network.
    Network(network::Sample),
    /// The configuration was saved, or not.
    Saved(Result<(), String>),
}

/// A popup, laid out and wired to its worker.
pub struct MonitorPopup {
    appearance: Appearance,
    fonts: Fonts,
    popup: Popup,
    layout: Layout,
    worker: Sender<Config>,
}

impl MonitorPopup {
    /// The popup, before anything is sampled.
    pub fn new(appearance: Appearance, fonts: Fonts, popup: Popup, worker: Sender<Config>) -> Self {
        let layout = Layout::new(&appearance, &popup, 1);
        Self {
            appearance,
            fonts,
            popup,
            layout,
            worker,
        }
    }

    fn apply(&self, outcome: Outcome) -> AnyOutcome {
        match outcome {
            Outcome::Unchanged => AnyOutcome::Unchanged,
            Outcome::Redraw => AnyOutcome::Redraw,
            Outcome::Save(config) => {
                let _ = self.worker.send(config);
                AnyOutcome::Redraw
            }
            Outcome::Close => AnyOutcome::Close,
        }
    }
}

impl Widget for MonitorPopup {
    type Event = Event;

    fn layout(&mut self, scale: u32) -> Size {
        self.layout = Layout::new(&self.appearance, &self.popup, scale);
        self.layout.size
    }

    fn paint(&mut self, frame: &mut Frame<'_>) {
        view::paint(
            frame,
            &self.layout,
            &self.appearance,
            &mut self.fonts,
            &self.popup,
        );
    }

    fn key(&mut self, key: Key) -> AnyOutcome {
        let outcome = self.popup.key(key);
        self.apply(outcome)
    }

    fn pointer(&mut self, at: Option<Point>) -> AnyOutcome {
        let target = at.and_then(|p| self.layout.hit(p));
        let outcome = self.popup.hover_over(target);
        self.apply(outcome)
    }

    fn press(&mut self, at: Point) -> AnyOutcome {
        let outcome = self
            .layout
            .hit(at)
            .map_or(Outcome::Unchanged, |t| self.popup.click(t));
        self.apply(outcome)
    }

    fn event(&mut self, event: Event) -> AnyOutcome {
        let outcome = match event {
            Event::System(s) => self.popup.system(s),
            Event::Network(s) => self.popup.network(s),
            Event::Saved(result) => self.popup.saved(result),
        };
        self.apply(outcome)
    }
}
