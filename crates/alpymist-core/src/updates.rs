//! Which installed packages have updates, asked fresh and without root.
//!
//! apk's own cache of the indexes is root's, and only as new as the last
//! `apk update`, so anything that reads it can say nothing is waiting while
//! a fix is out. `apk --no-cache list --upgradable` fetches the indexes into
//! memory instead, as any account. The watchdog's `updates` watch asks it
//! every few hours and keeps what it found in [`path`], for the bar and the
//! Store; the Store asks apk itself only when nothing is kept.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// One installed package with a newer version to go to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Update {
    /// The package.
    pub name: String,
    /// The version installed when it was asked.
    pub from: String,
    /// The version it would go to.
    pub to: String,
}

/// What one asking found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Found {
    /// The updates, by name.
    pub updates: Vec<Update>,
    /// Whether every repository answered: when not, there may be more.
    pub whole: bool,
}

/// Ask apk, fetching every repository's index.
///
/// # Errors
/// apk could not be run, or failed.
pub fn fetch() -> Result<Found, String> {
    let out = Command::new("apk")
        .args(["--no-cache", "list", "--upgradable"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("apk: {e}"))?;
    if !out.status.success() {
        return Err(format!("apk: {}", out.status));
    }
    Ok(Found {
        updates: parse(&String::from_utf8_lossy(&out.stdout)),
        whole: whole(&String::from_utf8_lossy(&out.stderr)),
    })
}

/// Whether every repository answered, from what apk said beside its list:
/// it warns of each index it could not fetch, and lists from the rest. Its
/// other warnings say nothing about what is missing.
fn whole(said: &str) -> bool {
    !said.lines().any(|l| l.contains("fetching"))
}

/// The updates in what `apk list --upgradable` printed:
/// `name-2-r0 arch {origin} (license) [upgradable from: name-1-r0]`.
#[must_use]
pub fn parse(listed: &str) -> Vec<Update> {
    let mut updates: Vec<Update> = listed
        .lines()
        .filter_map(|line| {
            let to = line.split_whitespace().next()?;
            let from = line.split("[upgradable from: ").nth(1)?.strip_suffix(']')?;
            let (name, to) = split(to)?;
            let (same, from) = split(from)?;
            (same == name).then(|| Update {
                name: name.to_owned(),
                from: from.to_owned(),
                to: to.to_owned(),
            })
        })
        .collect();
    updates.sort();
    updates
}

/// A package's name and version: `py3-foo-1.2-r3` is `py3-foo` and `1.2-r3`.
/// apk requires the `-rN`, and the version has no `-` of its own before it.
fn split(package: &str) -> Option<(&str, &str)> {
    let (rest, release) = package.rsplit_once('-')?;
    if !release.starts_with('r') {
        return None;
    }
    let (name, _) = rest.rsplit_once('-')?;
    Some((name, &package[name.len() + 1..]))
}

/// Where the watch keeps what it last found: in the session's runtime
/// directory. The watch takes it away when the session ends; one left by a
/// session that did not end well is read through [`waiting`], so what has
/// been installed since is not shown.
#[must_use]
pub fn path() -> Option<PathBuf> {
    let runtime = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty())?;
    Some(PathBuf::from(runtime).join("alpymist-updates"))
}

/// The updates as kept in [`path`]: `name from to`, a line each.
#[must_use]
pub fn to_text(updates: &[Update]) -> String {
    updates.iter().fold(String::new(), |mut text, u| {
        let _ = writeln!(text, "{} {} {}", u.name, u.from, u.to);
        text
    })
}

/// The updates in a file [`to_text`] wrote.
#[must_use]
pub fn from_text(text: &str) -> Vec<Update> {
    text.lines()
        .filter_map(|line| {
            let mut words = line.split_whitespace();
            Some(Update {
                name: words.next()?.to_owned(),
                from: words.next()?.to_owned(),
                to: words.next()?.to_owned(),
            })
        })
        .collect()
}

/// Those of `updates` still waiting, given apk's database of what is
/// installed: a package no longer at the version it was asked at has been
/// updated, or removed, since.
#[must_use]
pub fn waiting(updates: Vec<Update>, installed_db: &str) -> Vec<Update> {
    let mut installed: HashMap<&str, &str> = HashMap::new();
    let mut name = None;
    for line in installed_db.lines() {
        if let Some(n) = line.strip_prefix("P:") {
            name = Some(n);
        } else if let (Some(v), Some(n)) = (line.strip_prefix("V:"), name.take()) {
            installed.insert(n, v);
        }
    }
    updates
        .into_iter()
        .filter(|u| installed.get(u.name.as_str()) == Some(&u.from.as_str()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{Update, from_text, parse, split, to_text, waiting, whole};

    // What apk-tools 3.0.12 printed on Alpine 3.25, with a warning's line
    // mixed in as a terminal would show it.
    const LISTED: &str = "\
ssl_client-1.38.0-r10 x86_64 {busybox} (GPL-2.0-only) [upgradable from: ssl_client-1.38.0-r9]
WARNING: fetching https://cdn.alpinelinux.org/v3.25/community/x86_64/APKINDEX.tar.gz: DNS: transient error (try again later)
alpymist-0.7.1_git20261215091611-r197 aarch64 {alpymist} (MIT OR Apache-2.0) [upgradable from: alpymist-0.7.0_git20261214184953-r195]
py3-foo-bar-2.0-r0 noarch {py3-foo-bar} (MIT) [upgradable from: py3-foo-bar-1.9-r1]
";

    fn update(name: &str, from: &str, to: &str) -> Update {
        Update {
            name: name.into(),
            from: from.into(),
            to: to.into(),
        }
    }

    #[test]
    fn only_an_index_not_fetched_makes_a_look_partial() {
        assert!(whole(""));
        assert!(whole(
            "WARNING: opening /var/lib/old: No such file or directory\n"
        ));
        assert!(!whole(
            "WARNING: fetching https://cdn.alpinelinux.org/v3.25/main/x86_64/APKINDEX.tar.gz: \
             DNS: transient error (try again later)\n"
        ));
    }

    #[test]
    fn names_and_versions_are_told_apart() {
        assert_eq!(split("busybox-1.38.0-r10"), Some(("busybox", "1.38.0-r10")));
        assert_eq!(split("py3-foo-bar-2.0-r0"), Some(("py3-foo-bar", "2.0-r0")));
        assert_eq!(split("nodash"), None);
        assert_eq!(split("name-1.0"), None);
    }

    #[test]
    fn the_listed_updates_are_read_and_nothing_else() {
        assert_eq!(
            parse(LISTED),
            [
                update(
                    "alpymist",
                    "0.7.0_git20261214184953-r195",
                    "0.7.1_git20261215091611-r197"
                ),
                update("py3-foo-bar", "1.9-r1", "2.0-r0"),
                update("ssl_client", "1.38.0-r9", "1.38.0-r10"),
            ]
        );
        assert!(parse("").is_empty());
    }

    #[test]
    fn what_is_kept_reads_back_as_it_was() {
        let all = parse(LISTED);
        assert_eq!(from_text(&to_text(&all)), all);
        assert!(from_text("half a\n").is_empty());
    }

    #[test]
    fn an_update_installed_since_is_no_longer_waiting() {
        let db = "C:Q1x\nP:ssl_client\nV:1.38.0-r10\nA:x86_64\n\nP:py3-foo-bar\nV:1.9-r1\n\n";
        // ssl_client was upgraded, alpymist removed, py3-foo-bar still waits.
        assert_eq!(
            waiting(parse(LISTED), db),
            [update("py3-foo-bar", "1.9-r1", "2.0-r0")]
        );
    }
}
