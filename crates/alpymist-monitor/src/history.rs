//! The last two minutes, for the graphs.
//!
//! The bar's own programs sample every [`INTERVAL`] whether a popup is open
//! or not, and keep what they saw in a small file in `$XDG_RUNTIME_DIR`, so a
//! popup opens with its graphs already drawn and carries them on from there.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::Duration;

/// How often the bar and the popups sample.
pub const INTERVAL: Duration = Duration::from_secs(2);
/// How many samples a graph holds: two minutes of them.
pub const LENGTH: usize = 60;

/// Two series sampled together: the processor and memory, or down and up.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct History {
    /// The first, oldest first.
    pub first: VecDeque<f64>,
    /// The second, oldest first.
    pub second: VecDeque<f64>,
}

impl History {
    /// Add a sample, forgetting the oldest beyond [`LENGTH`].
    pub fn push(&mut self, first: f64, second: f64) {
        for (series, value) in [(&mut self.first, first), (&mut self.second, second)] {
            series.push_back(if value.is_finite() { value } else { 0.0 });
            while series.len() > LENGTH {
                series.pop_front();
            }
        }
    }

    /// The file's text: a line a sample.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut out = String::new();
        for (a, b) in self.first.iter().zip(&self.second) {
            let _ = writeln!(out, "{a} {b}");
        }
        out
    }

    /// Read a file's text; a line that does not parse is skipped.
    #[must_use]
    pub fn parse(text: &str) -> Self {
        let mut out = Self::default();
        for line in text.lines() {
            let mut words = line.split_whitespace().map(str::parse::<f64>);
            if let (Some(Ok(a)), Some(Ok(b))) = (words.next(), words.next()) {
                out.push(a, b);
            }
        }
        out
    }

    /// Read what the bar kept as `name`; nothing if it kept nothing.
    #[must_use]
    pub fn load(name: &str) -> Self {
        path(name)
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map_or_else(Self::default, |t| Self::parse(&t))
    }

    /// Keep this as `name`, for a popup to open with. Failing to is no
    /// reason to stop the bar.
    pub fn save(&self, name: &str) {
        let Some(path) = path(name) else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        // One bar a screen runs one of these each: a file of its own to write.
        let temporary = path.with_extension(format!("{}.new", std::process::id()));
        if std::fs::write(&temporary, self.to_text()).is_ok() {
            let _ = std::fs::rename(&temporary, &path);
        }
    }
}

fn path(name: &str) -> Option<PathBuf> {
    let dir = std::env::var_os("XDG_RUNTIME_DIR").filter(|d| !d.is_empty())?;
    Some(PathBuf::from(dir).join("alpymist-monitor").join(name))
}

#[cfg(test)]
mod tests {
    use super::{History, LENGTH};

    #[test]
    fn it_holds_two_minutes_and_reads_back() {
        let mut h = History::default();
        for i in 0..LENGTH + 5 {
            #[allow(clippy::cast_precision_loss)]
            h.push(i as f64, 0.5);
        }
        assert_eq!(h.first.len(), LENGTH);
        assert!((h.first[0] - 5.0).abs() < f64::EPSILON);
        h.push(f64::NAN, 1.0);
        assert!(h.first.back().unwrap().abs() < f64::EPSILON);
        assert_eq!(History::parse(&h.to_text()), h);
        assert_eq!(History::parse("1 2\nnonsense\n3\n").first.len(), 1);
    }
}
