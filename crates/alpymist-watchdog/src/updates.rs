//! Saying when updates are waiting.
//!
//! Nothing installs updates by itself (ADR 0011): a fix that is published
//! does nothing for a machine nobody updates. So every few hours apk is asked,
//! as the account, which installed packages have newer versions, from indexes
//! fetched fresh into memory — apk's own cache is root's, and is only as new
//! as the last `apk update`. A set of updates not told of before puts up a
//! notice; the same set is not told of twice. Installing them stays the
//! person's: Update › Everything in the menu.
//!
//! `updates.notify` turns it off: read before each look, so a change shows
//! at the next one, and off means apk is not asked at all.

use std::collections::BTreeSet;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

/// How long after login the first look waits: the network may not be up.
const FIRST: Duration = Duration::from_mins(2);
/// How often to look again.
const EVERY: Duration = Duration::from_hours(6);
/// How soon to look again when the repositories could not all be reached.
const RETRY: Duration = Duration::from_mins(30);
/// How often to check that Hyprland is still there while waiting.
const TICK: Duration = Duration::from_secs(20);

/// What one look found: the updates, by `name-version`, and whether every
/// repository answered.
struct Look {
    updates: BTreeSet<String>,
    whole: bool,
}

/// Whether the account wants to be told. A setting that cannot be read is
/// taken as its default, on.
fn wanted() -> bool {
    alpymist_settings::Settings::new()
        .get(&alpymist_settings::Env::detect(), "updates.notify")
        .map_or(true, |v| v.as_bool() != Some(false))
}

/// Ask apk which installed packages have updates.
fn look() -> Result<Look, String> {
    let out = Command::new("apk")
        .args(["--no-cache", "list", "--upgradable"])
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("apk: {e}"))?;
    if !out.status.success() {
        return Err(format!("apk: {}", out.status));
    }
    Ok(Look {
        updates: updates(&String::from_utf8_lossy(&out.stdout)),
        // apk warns of a repository it could not fetch and lists the rest:
        // what it lists is still so, but there may be more.
        whole: out.stderr.is_empty(),
    })
}

/// The updates in what `apk list --upgradable` printed: each line's first
/// word, the package and the version it would go to.
fn updates(listed: &str) -> BTreeSet<String> {
    listed
        .lines()
        .filter(|l| l.contains("[upgradable from:"))
        .filter_map(|l| l.split_whitespace().next())
        .map(str::to_owned)
        .collect()
}

/// What to say of `found`, given what was told of last: nothing when there
/// is nothing, or nothing new.
fn notice(found: &BTreeSet<String>, told: &BTreeSet<String>) -> Option<(String, String)> {
    if found.is_empty() || found.is_subset(told) {
        return None;
    }
    let summary = match found.len() {
        1 => "An update is waiting".to_owned(),
        n => format!("{n} updates are waiting"),
    };
    Some((
        summary,
        "Update › Everything in the menu installs them.".to_owned(),
    ))
}

/// A string in `GVariant`'s text format, which `gdbus call` reads its
/// arguments in.
fn gvariant_string(text: &str) -> String {
    format!("'{}'", text.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// Put a notification up, for the desktop's usual while. One that could not
/// be sent is said again with the next set of updates.
fn tell(summary: &str, body: &str) {
    let sent = Command::new("gdbus")
        .args([
            "call",
            "--session",
            "--timeout",
            "5",
            "--dest",
            "org.freedesktop.Notifications",
            "--object-path",
            "/org/freedesktop/Notifications",
            "--method",
            "org.freedesktop.Notifications.Notify",
            // Whatever follows is the method's arguments, not options.
            "--",
            "'Alpymist'",
            "0",
            "'software-update-available'",
        ])
        .arg(gvariant_string(summary))
        .arg(gvariant_string(body))
        .args(["[]", "{}", "-1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .status();
    if let Err(e) = sent {
        eprintln!("alpymist watchdog: updates: gdbus: {e}");
    }
}

/// Wait `how_long`, or less if Hyprland ends first: whether it is still
/// there.
fn wait(how_long: Duration, socket: &Path) -> bool {
    let until = Instant::now() + how_long;
    while Instant::now() < until {
        std::thread::sleep(TICK.min(until - Instant::now()));
        if !socket.exists() {
            return false;
        }
    }
    true
}

/// Look for updates every so often, and say when there are new ones, until
/// Hyprland ends.
///
/// # Errors
/// There is no Hyprland session to say it in.
pub fn run() -> Result<(), String> {
    let socket = alpymist_displays::watch::socket().ok_or("not in a Hyprland session")?;
    let mut told = BTreeSet::new();
    let mut next = FIRST;
    while wait(next, &socket) {
        next = EVERY;
        if !wanted() {
            // Asked again when turned back on: nothing told of is remembered.
            told.clear();
            continue;
        }
        match look() {
            Ok(found) => {
                if !found.whole {
                    next = RETRY;
                }
                if let Some((summary, body)) = notice(&found.updates, &told) {
                    tell(&summary, &body);
                }
                // Installed since, or gone: a later return is news again.
                told = found.updates;
            }
            Err(e) => {
                eprintln!("alpymist watchdog: updates: {e}");
                next = RETRY;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{notice, updates};
    use std::collections::BTreeSet;

    // What apk-tools 3.0.12 printed on Alpine 3.25, with a warning's line
    // mixed in as a terminal would show it.
    const LISTED: &str = "\
busybox-1.38.0-r10 x86_64 {busybox} (GPL-2.0-only) [upgradable from: busybox-1.38.0-r9]
WARNING: fetching https://cdn.alpinelinux.org/v3.25/community/x86_64/APKINDEX.tar.gz: DNS: transient error (try again later)
ssl_client-1.38.0-r10 x86_64 {busybox} (GPL-2.0-only) [upgradable from: ssl_client-1.38.0-r9]
";

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|&n| n.to_owned()).collect()
    }

    #[test]
    fn the_listed_updates_are_read_and_nothing_else() {
        assert_eq!(
            updates(LISTED),
            set(&["busybox-1.38.0-r10", "ssl_client-1.38.0-r10"])
        );
        assert!(updates("").is_empty());
    }

    #[test]
    fn only_updates_not_told_of_are_told_of() {
        let two = set(&["a-2-r0", "b-2-r0"]);
        assert_eq!(notice(&set(&[]), &set(&[])), None);
        let (summary, _) = notice(&two, &set(&[])).unwrap();
        assert_eq!(summary, "2 updates are waiting");
        assert_eq!(notice(&two, &two), None);
        // Some installed, nothing new: still nothing to say.
        assert_eq!(notice(&set(&["a-2-r0"]), &two), None);
        // A newer version of one already told of is news.
        let (summary, _) = notice(&set(&["a-3-r0"]), &two).unwrap();
        assert_eq!(summary, "An update is waiting");
    }
}
