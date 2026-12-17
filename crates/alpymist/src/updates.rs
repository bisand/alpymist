//! `alpymist updates`: which installed packages have updates.
//!
//! Alone, it asks apk now, fetching the indexes as the account, and lists
//! them. With `--waybar` it is the bar's updates icon: it reads only what the
//! watchdog's `updates` watch last found, drops what has been installed
//! since, and prints nothing when nothing waits, which hides the icon. The bar
//! runs it every minute, so it fetches nothing itself.

use alpymist_core::updates::{self, Update};

/// apk's database of what is installed.
const INSTALLED: &str = "/lib/apk/db/installed";
/// The icon, as the menu's Update › Everything has it.
const ICON: &str = "󰚰";

/// Run `alpymist updates`.
///
/// # Errors
/// apk could not be asked.
pub fn run(waybar: bool) -> Result<(), Box<dyn std::error::Error>> {
    if waybar {
        let kept = updates::path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .unwrap_or_default();
        let waiting = if kept.trim().is_empty() {
            Vec::new()
        } else {
            let db = std::fs::read_to_string(INSTALLED).unwrap_or_default();
            updates::waiting(updates::from_text(&kept), &db)
        };
        if let Some(json) = bar(&waiting) {
            println!("{json}");
        }
        return Ok(());
    }
    let found = updates::fetch()?;
    if found.updates.is_empty() {
        println!("No updates waiting.");
    }
    for u in &found.updates {
        println!("{}  {} → {}", u.name, u.from, u.to);
    }
    if !found.whole {
        eprintln!("Not every repository could be reached: there may be more.");
    }
    Ok(())
}

/// The bar's line for `waiting`, or none to hide the icon.
fn bar(waiting: &[Update]) -> Option<String> {
    let tooltip = match waiting.len() {
        0 => return None,
        1 => format!("{} has an update\nClick to open the Store", waiting[0].name),
        n => format!("{n} updates are waiting\nClick to open the Store"),
    };
    Some(
        serde_json::json!({
            "text": ICON,
            "tooltip": tooltip,
            "class": "waiting",
        })
        .to_string(),
    )
}

#[cfg(test)]
mod tests {
    use super::bar;
    use alpymist_core::updates::Update;

    fn update(name: &str) -> Update {
        Update {
            name: name.into(),
            from: "1-r0".into(),
            to: "2-r0".into(),
        }
    }

    #[test]
    fn the_icon_shows_only_while_something_waits() {
        assert_eq!(bar(&[]), None);
        let one: serde_json::Value =
            serde_json::from_str(&bar(&[update("foot")]).unwrap()).unwrap();
        assert_eq!(
            one["tooltip"],
            "foot has an update\nClick to open the Store"
        );
        let two: serde_json::Value =
            serde_json::from_str(&bar(&[update("a"), update("b")]).unwrap()).unwrap();
        assert!(
            two["tooltip"]
                .as_str()
                .unwrap()
                .starts_with("2 updates are waiting")
        );
    }
}
