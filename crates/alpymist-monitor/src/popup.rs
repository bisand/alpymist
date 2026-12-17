//! The popups' state, and what every key and click does to them.
//!
//! No pixels and no files: samples come in through [`Popup::system`] and
//! [`Popup::network`], and a [`Outcome::Save`] goes to the worker, which
//! writes the configuration. Both popups are one [`Popup`] on one of two
//! [`Page`]s, since all they do with keys is the same: Tab and the arrows
//! walk the controls, Left and Right choose how processes are sorted, and
//! Enter or Space tick a box.

use crate::config::Config;
use crate::history::History;
use crate::{network, system};
use alpymist_widget::Key;
use alpymist_widget::focus::FocusRing;

/// How many processes are listed.
pub const ROWS: usize = 5;

/// Which popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Page {
    /// The processor and memory.
    System,
    /// The network.
    Network,
}

impl Page {
    /// The popup's name: its socket and its layer surface's namespace, and
    /// the file the bar keeps its graph in.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::System => "alpymist-monitor-system",
            Self::Network => "alpymist-monitor-network",
        }
    }
}

/// How the processes are sorted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sort {
    /// Busiest first.
    Processor,
    /// Largest first.
    Memory,
}

impl Sort {
    /// Both, in the order drawn.
    pub const ALL: [Self; 2] = [Self::Processor, Self::Memory];

    /// The name shown.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Processor => "Processor",
            Self::Memory => "Memory",
        }
    }
}

/// A "Show in the bar" box.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    /// How busy the processor is.
    Processor,
    /// Its temperature.
    Temperature,
    /// Memory used.
    Memory,
    /// Traffic in.
    Download,
    /// Traffic out.
    Upload,
}

impl Show {
    /// The name shown.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Processor => "Processor %",
            Self::Temperature => "Temperature",
            Self::Memory => "Memory %",
            Self::Download => "Download rate",
            Self::Upload => "Upload rate",
        }
    }

    /// The boxes on a page, in the order drawn.
    #[must_use]
    pub fn on(page: Page) -> &'static [Self] {
        match page {
            Page::System => &[Self::Processor, Self::Temperature, Self::Memory],
            Page::Network => &[Self::Download, Self::Upload],
        }
    }
}

/// Which control has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Focus {
    /// The sort, one stop.
    Sort,
    /// A box.
    Show(Show),
}

/// Something that can be clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    /// A sort.
    Sort(Sort),
    /// A box.
    Show(Show),
}

/// What the host should do after an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing visible changed.
    Unchanged,
    /// Paint again.
    Redraw,
    /// Save this, and paint again.
    Save(Config),
    /// Close the popup.
    Close,
}

/// A popup.
#[derive(Debug, Clone, PartialEq)]
pub struct Popup {
    page: Page,
    config: Config,
    model: String,
    system: system::State,
    network: network::State,
    loaded: bool,
    sort: Sort,
    focus: FocusRing<Focus>,
    hover: Option<Target>,
    error: Option<String>,
}

impl Popup {
    /// A popup on `page`, with the graphs the bar kept and the processor's
    /// name, before anything is sampled.
    #[must_use]
    pub fn new(page: Page, config: Config, history: History, model: String) -> Self {
        let first = match page {
            Page::System => Focus::Sort,
            Page::Network => Focus::Show(Show::Download),
        };
        Self {
            page,
            config,
            model,
            system: if page == Page::System {
                system::State::with_history(history.clone())
            } else {
                system::State::default()
            },
            network: if page == Page::Network {
                network::State::with_history(history)
            } else {
                network::State::default()
            },
            loaded: false,
            sort: Sort::Processor,
            focus: FocusRing::new(first),
            hover: None,
            error: None,
        }
    }

    /// Which popup this is.
    #[must_use]
    pub fn page(&self) -> Page {
        self.page
    }

    /// The processor's name.
    #[must_use]
    pub fn model(&self) -> &str {
        &self.model
    }

    /// The processor and memory.
    #[must_use]
    pub fn system_state(&self) -> &system::State {
        &self.system
    }

    /// The network.
    #[must_use]
    pub fn network_state(&self) -> &network::State {
        &self.network
    }

    /// Whether a sample has arrived.
    #[must_use]
    pub fn loaded(&self) -> bool {
        self.loaded
    }

    /// How processes are sorted.
    #[must_use]
    pub fn sort(&self) -> Sort {
        self.sort
    }

    /// The processes listed, in order.
    #[must_use]
    pub fn rows(&self) -> Vec<&system::Row> {
        match self.sort {
            Sort::Processor => self.system.by_cpu(ROWS),
            Sort::Memory => self.system.by_memory(ROWS),
        }
    }

    /// Whether a box is ticked.
    #[must_use]
    pub fn shown(&self, show: Show) -> bool {
        let (s, n) = (&self.config.system, &self.config.network);
        match show {
            Show::Processor => s.processor,
            Show::Temperature => s.temperature,
            Show::Memory => s.memory,
            Show::Download => n.download,
            Show::Upload => n.upload,
        }
    }

    /// Which control has the keyboard.
    #[must_use]
    pub fn focus(&self) -> Focus {
        self.focus.get()
    }

    /// Whether to draw the focus ring.
    #[must_use]
    pub fn focus_visible(&self) -> bool {
        self.focus.visible()
    }

    /// What the pointer is over.
    #[must_use]
    pub fn hover(&self) -> Option<Target> {
        self.hover
    }

    /// Why saving failed, if it did.
    #[must_use]
    pub fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The controls Tab stops at, in the order drawn.
    #[must_use]
    pub fn focus_order(&self) -> Vec<Focus> {
        let mut order = Vec::new();
        if self.page == Page::System {
            order.push(Focus::Sort);
        }
        order.extend(Show::on(self.page).iter().map(|s| Focus::Show(*s)));
        order
    }

    /// A sample of the processor and memory.
    pub fn system(&mut self, sample: system::Sample) -> Outcome {
        self.system.update(sample);
        self.loaded = true;
        Outcome::Redraw
    }

    /// A sample of the network.
    pub fn network(&mut self, sample: network::Sample) -> Outcome {
        self.network.update(sample);
        self.loaded = true;
        Outcome::Redraw
    }

    /// The worker saved, or could not.
    pub fn saved(&mut self, result: Result<(), String>) -> Outcome {
        let error = result.err();
        let changed = error != self.error;
        self.error = error;
        alpymist_widget::Outcome::redraw_if(changed).into()
    }

    fn toggle(&mut self, show: Show) -> Outcome {
        let (s, n) = (&mut self.config.system, &mut self.config.network);
        let flag = match show {
            Show::Processor => &mut s.processor,
            Show::Temperature => &mut s.temperature,
            Show::Memory => &mut s.memory,
            Show::Download => &mut n.download,
            Show::Upload => &mut n.upload,
        };
        *flag = !*flag;
        Outcome::Save(self.config)
    }

    fn set_sort(&mut self, sort: Sort) -> Outcome {
        let changed = sort != self.sort;
        self.sort = sort;
        alpymist_widget::Outcome::redraw_if(changed).into()
    }

    /// A key was pressed.
    pub fn key(&mut self, key: Key) -> Outcome {
        let before = self.focus;
        let focus = self.focus.get();
        let outcome = match key {
            Key::Escape => Outcome::Close,
            Key::Tab | Key::Down => self.step(1),
            Key::BackTab | Key::Up => self.step(-1),
            Key::Left | Key::Right if focus == Focus::Sort => {
                self.focus.set(focus);
                self.set_sort(if key == Key::Left {
                    Sort::Processor
                } else {
                    Sort::Memory
                })
            }
            Key::Enter | Key::Space => {
                self.focus.set(focus);
                match focus {
                    Focus::Sort => self.set_sort(match self.sort {
                        Sort::Processor => Sort::Memory,
                        Sort::Memory => Sort::Processor,
                    }),
                    Focus::Show(s) => self.toggle(s),
                }
            }
            _ => Outcome::Unchanged,
        };
        if outcome == Outcome::Unchanged && before != self.focus {
            Outcome::Redraw
        } else {
            outcome
        }
    }

    fn step(&mut self, by: isize) -> Outcome {
        alpymist_widget::Outcome::redraw_if(self.focus.step(&self.focus_order(), by)).into()
    }

    /// The pointer moved over `target`, or off everything.
    pub fn hover_over(&mut self, target: Option<Target>) -> Outcome {
        let changed = target != self.hover;
        self.hover = target;
        alpymist_widget::Outcome::redraw_if(changed).into()
    }

    /// `target` was clicked. The focus goes where the click did.
    pub fn click(&mut self, target: Target) -> Outcome {
        match target {
            Target::Sort(s) => {
                self.focus.click(Focus::Sort);
                self.set_sort(s);
                Outcome::Redraw
            }
            Target::Show(s) => {
                self.focus.click(Focus::Show(s));
                self.toggle(s)
            }
        }
    }
}

impl From<alpymist_widget::Outcome> for Outcome {
    fn from(o: alpymist_widget::Outcome) -> Self {
        match o {
            alpymist_widget::Outcome::Unchanged => Self::Unchanged,
            alpymist_widget::Outcome::Redraw => Self::Redraw,
            alpymist_widget::Outcome::Close => Self::Close,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn system() -> Popup {
        let mut p = Popup::new(
            Page::System,
            Config::default(),
            History::default(),
            String::new(),
        );
        let (a, b) = system::tests::two();
        p.system(a);
        p.system(b);
        p
    }

    #[test]
    fn processes_sort_by_either() {
        let mut p = system();
        assert_eq!(p.rows()[0].name, "firefox");
        assert_eq!(p.rows().len(), 3);
        assert_eq!(p.click(Target::Sort(Sort::Memory)), Outcome::Redraw);
        let names: Vec<&str> = p.rows().iter().map(|r| r.name.as_str()).collect();
        assert_eq!(names, ["firefox", "cargo", "hx"]);
        assert!(!p.focus_visible(), "a click shows no ring");
        assert_eq!(p.key(Key::Left), Outcome::Redraw);
        assert_eq!(p.sort(), Sort::Processor);
        assert_eq!(p.key(Key::Enter), Outcome::Redraw);
        assert_eq!(p.sort(), Sort::Memory);
    }

    #[test]
    fn ticking_a_box_saves_it_and_a_failure_is_said() {
        let mut p = system();
        p.key(Key::Tab);
        p.key(Key::Tab);
        assert_eq!(p.focus(), Focus::Show(Show::Processor));
        let Outcome::Save(c) = p.key(Key::Space) else {
            panic!("expected a save");
        };
        assert!(c.system.processor && p.shown(Show::Processor));
        assert_eq!(p.saved(Err("read-only".into())), Outcome::Redraw);
        assert_eq!(p.error(), Some("read-only"));
        assert_eq!(p.saved(Ok(())), Outcome::Redraw);
        assert_eq!(p.saved(Ok(())), Outcome::Unchanged);
    }

    #[test]
    fn the_network_has_its_own_boxes_and_no_sort() {
        let mut p = Popup::new(
            Page::Network,
            Config::default(),
            History::default(),
            String::new(),
        );
        assert_eq!(
            p.focus_order(),
            [Focus::Show(Show::Download), Focus::Show(Show::Upload)]
        );
        assert_eq!(p.key(Key::Left), Outcome::Unchanged);
        let Outcome::Save(c) = p.click(Target::Show(Show::Upload)) else {
            panic!("expected a save");
        };
        assert!(c.network.upload && !c.network.download);
        assert_eq!(p.key(Key::Escape), Outcome::Close);
    }
}
