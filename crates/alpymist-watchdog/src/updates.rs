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
//! What a look found is kept in `alpymist_core::updates::path()`, for the
//! bar's updates icon, until the next look or the end of the session.
//!
//! `updates.notify` turns it off: read before each look, so a change shows
//! at the next one, and off means apk is not asked at all and the bar shows
//! nothing.

use alpymist_core::updates::{self, Update};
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

/// Whether the account wants to be told. A setting that cannot be read is
/// taken as its default, on.
fn wanted() -> bool {
    alpymist_settings::Settings::new()
        .get(&alpymist_settings::Env::detect(), "updates.notify")
        .map_or(true, |v| v.as_bool() != Some(false))
}

/// Keep what was found for the bar. One that could not be kept shows
/// nothing there, and the notice says it all the same.
fn keep(updates: &[Update]) {
    let Some(path) = updates::path() else { return };
    if let Err(e) = std::fs::write(&path, updates::to_text(updates)) {
        eprintln!("alpymist watchdog: updates: {}: {e}", path.display());
    }
}

/// What was kept at the last look.
fn kept() -> Vec<Update> {
    updates::path()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|text| updates::from_text(&text))
        .unwrap_or_default()
}

/// What to keep after a look, and what has been told of. A look that missed a
/// repository — offline, most often — only adds: what it could not see may
/// still be waiting, and was told of already.
fn after(
    found: updates::Found,
    kept: Vec<Update>,
    told: &BTreeSet<String>,
) -> (Vec<Update>, BTreeSet<String>) {
    let mut now = found.updates;
    if found.whole {
        return (now.clone(), named(&now));
    }
    for u in kept {
        if !now.contains(&u) {
            now.push(u);
        }
    }
    let seen = named(&now);
    (now, seen.union(told).cloned().collect())
}

/// Take away what was kept, so the bar shows nothing.
fn forget() {
    if let Some(path) = updates::path() {
        let _ = std::fs::remove_file(path);
    }
}

/// Each update by what it goes to: `name-to`.
fn named(found: &[Update]) -> BTreeSet<String> {
    found
        .iter()
        .map(|u| format!("{}-{}", u.name, u.to))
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
            // Asked again when turned back on: nothing told of is remembered,
            // and turning it on shows within half an hour.
            told.clear();
            forget();
            next = RETRY;
            continue;
        }
        match updates::fetch() {
            Ok(found) => {
                if !found.whole {
                    next = RETRY;
                }
                let (now, seen) = after(found, kept(), &told);
                keep(&now);
                if let Some((summary, body)) = notice(&named(&now), &told) {
                    tell(&summary, &body);
                }
                // Installed since, or gone: a later return is news again.
                told = seen;
            }
            Err(e) => {
                eprintln!("alpymist watchdog: updates: {e}");
                next = RETRY;
            }
        }
    }
    forget();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{after, named, notice};
    use alpymist_core::updates::{Found, Update};
    use std::collections::BTreeSet;

    fn set(names: &[&str]) -> BTreeSet<String> {
        names.iter().map(|&n| n.to_owned()).collect()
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

    fn update(name: &str) -> Update {
        Update {
            name: name.into(),
            from: "1-r0".into(),
            to: "2-r0".into(),
        }
    }

    #[test]
    fn a_look_that_missed_a_repository_forgets_nothing() {
        let both = vec![update("a"), update("b")];
        let (kept, told) = after(
            Found {
                updates: both.clone(),
                whole: true,
            },
            Vec::new(),
            &BTreeSet::new(),
        );
        assert_eq!(kept, both);
        // Offline: apk lists nothing. The bar keeps both, and neither is new.
        let offline = Found {
            updates: Vec::new(),
            whole: false,
        };
        let (still, told_after) = after(offline, kept.clone(), &told);
        assert_eq!(still, both);
        assert_eq!(told_after, told);
        assert_eq!(notice(&named(&still), &told), None);
        // Whole again, with one installed meanwhile: only the other stays.
        let (now, _) = after(
            Found {
                updates: vec![update("b")],
                whole: true,
            },
            still,
            &told_after,
        );
        assert_eq!(now, [update("b")]);
    }
}
