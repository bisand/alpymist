//! The release channel: which Alpymist repository apk follows.
//!
//! A channel is the one Alpymist line in `/etc/apk/repositories` and, for dev,
//! the key its index is signed with (ADR 0006). Setting it switches both;
//! upgrading to it is apk's, as `alpymist channel` does after switching.
//!
//! Whether a notice says when updates are waiting is the account's, in its
//! `settings.toml`; the watchdog's `updates` watch reads it before each look
//! (ADR 0019).
//!
//! Moving to the next Alpine release is `alpymist base upgrade` in a
//! terminal, started by its button and by nothing else: it checks, says what
//! it will do and asks before it changes anything (ADR 0031).

use crate::env::Env;
use crate::model::{Applies, Choice, Kind, Scope, Setting, Value};
use crate::values::Values;
use alpymist_core::Channel;
use std::io::ErrorKind;
use std::path::Path;

/// apk's repositories.
pub const REPOSITORIES: &str = "etc/apk/repositories";
/// Where apk looks for keys.
pub const APK_KEYS: &str = "etc/apk/keys";

/// Moving to the next Alpine release.
pub const BASE: &str = "updates.base";
/// Whether a notice says when updates are waiting.
pub const NOTIFY: &str = "updates.notify";
/// Where that is kept.
const VALUES: &str = "alpymist/settings.toml";

/// The settings.
pub fn settings() -> Vec<Setting> {
    vec![
        channel(),
        Setting {
            id: NOTIFY,
            title: "Say when updates are waiting",
            description: "Every six hours, ask the repositories what has updates, put up a \
                          notice when there are new ones, and show an icon in the bar while they \
                          wait. Nothing is installed by itself either way.",
            keywords: &[
                "upgrade",
                "notice",
                "notification",
                "check",
                "security",
                "apk",
            ],
            kind: Kind::Switch,
            default: Value::Bool(true),
            scope: Scope::Account,
            applies: Applies::Now,
        },
        Setting {
            id: BASE,
            title: "Next Alpine release",
            description: "Move this computer to the Alpine release after the one it is on, once \
                          Alpymist is out for it. Opens a terminal that checks first, says what \
                          it replaces and asks. There is no way back to the older release.",
            keywords: &["alpine", "base", "version", "upgrade", "move", "newer"],
            kind: Kind::Action { label: "Check…" },
            default: Value::Text(String::new()),
            scope: Scope::Account,
            applies: Applies::Now,
        },
    ]
}

fn channel() -> Setting {
    Setting {
        id: "updates.channel",
        title: "Release channel",
        description: "Stable is released packages; dev is every change to main, and may break.",
        keywords: &["stable", "dev", "beta", "testing", "repository", "upgrade"],
        kind: Kind::Choice(vec![
            Choice::new("stable", "Stable"),
            Choice::new("dev", "Dev"),
        ]),
        default: Value::Text("stable".into()),
        scope: Scope::System,
        applies: Applies::NextUpdate,
    }
}

/// The channel the repositories file follows.
pub fn get(env: &Env, s: &Setting) -> Result<Value, String> {
    if s.id == BASE {
        // Nothing to read: it is a thing to do, not a thing to be.
        return Ok(Value::Text(String::new()));
    }
    if s.id == NOTIFY {
        return Ok(Values::load(&env.account(VALUES))?
            .get(NOTIFY)
            .unwrap_or_else(|| s.default.clone()));
    }
    let path = env.system(REPOSITORIES);
    let text = std::fs::read_to_string(&path).map_err(|e| crate::io_error(&path, &e))?;
    Ok(Value::Text(
        Channel::of_repositories(&text)
            .unwrap_or(Channel::Stable)
            .name()
            .into(),
    ))
}

/// Follow a channel, as root: trust its key before its index can be read,
/// and follow stable before distrusting dev's.
pub fn set(env: &Env, s: &Setting, value: Option<&Value>) -> Result<(), String> {
    if s.id == BASE {
        return super::system::in_terminal("alpymist base upgrade");
    }
    if s.id == NOTIFY {
        let path = env.account(VALUES);
        let mut values = Values::load(&path)?;
        match value {
            Some(v) => values.set(NOTIFY, v),
            None => values.remove(NOTIFY),
        }
        values.save(&path)?;
        // Off hides the bar's icon now, not at the watch's next look. Only on
        // the running system: a test's root is not the session's.
        if value.and_then(Value::as_bool) == Some(false)
            && env.root == Path::new("/")
            && let Some(kept) = alpymist_core::updates::path()
        {
            let _ = std::fs::remove_file(kept);
        }
        return Ok(());
    }
    let to: Channel = value.and_then(Value::as_text).unwrap_or("stable").parse()?;
    if let Some(key) = to.opt_in_key() {
        trust(env, key)?;
    }
    let path = env.system(REPOSITORIES);
    let text = std::fs::read_to_string(&path).map_err(|e| crate::io_error(&path, &e))?;
    let rewritten = to.rewrite_repositories(&text);
    if rewritten != text {
        crate::generated::replace(&path, &rewritten)?;
    }
    for other in Channel::ALL.into_iter().filter(|&c| c != to) {
        if let Some(key) = other.opt_in_key() {
            distrust(env, key)?;
        }
    }
    Ok(())
}

/// Copy a key `alpymist-keys` ships to where apk looks.
fn trust(env: &Env, key: &str) -> Result<(), String> {
    let shipped = env
        .root
        .join(Channel::SHIPPED_KEYS.trim_start_matches('/'))
        .join(key);
    let bytes = std::fs::read(&shipped).map_err(|e| {
        if e.kind() == ErrorKind::NotFound {
            format!(
                "{} is missing; upgrade alpymist-keys first",
                shipped.display()
            )
        } else {
            crate::io_error(&shipped, &e)
        }
    })?;
    let installed = env.system(APK_KEYS).join(key);
    crate::generated::replace(&installed, &String::from_utf8_lossy(&bytes))
}

/// Take a key away from where apk looks. Not there is done.
fn distrust(env: &Env, key: &str) -> Result<(), String> {
    let installed = env.system(APK_KEYS).join(key);
    match std::fs::remove_file(&installed) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(crate::io_error(&installed, &e)),
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::{APK_KEYS, REPOSITORIES};
    use crate::env::Env;
    use crate::{Settings, Value};
    use alpymist_core::Channel;
    use std::sync::Mutex;

    const CHANNEL: &str = "updates.channel";

    /// A system as installed, under the root `Env::test` gives a directory:
    /// its repositories, and the keys alpymist-keys ships outside apk's
    /// directory.
    fn system(name: &str, ran: &'static Mutex<Vec<String>>) -> (Env, std::path::PathBuf) {
        let dir =
            std::env::temp_dir().join(format!("alpymist-updates-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let env = Env::test(&dir, true, ran);
        let d = env.root.clone();
        let shipped = d.join(Channel::SHIPPED_KEYS.trim_start_matches('/'));
        std::fs::create_dir_all(&shipped).unwrap();
        std::fs::write(
            shipped.join(Channel::Dev.opt_in_key().unwrap()),
            "dev key\n",
        )
        .unwrap();
        std::fs::create_dir_all(d.join("etc/apk")).unwrap();
        std::fs::write(d.join(REPOSITORIES), installed(Channel::Stable)).unwrap();
        (env, d)
    }

    fn installed(channel: Channel) -> String {
        format!(
            "https://dl-cdn.alpinelinux.org/alpine/v3.24/main\n{}\n",
            channel.repository("v3.24")
        )
    }

    #[test]
    fn following_dev_trusts_its_key_and_stable_distrusts_it() {
        static RAN: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let (env, d) = system("switch", &RAN);
        let settings = Settings::new();
        let key = d.join(APK_KEYS).join(Channel::Dev.opt_in_key().unwrap());
        let repositories = || std::fs::read_to_string(d.join(REPOSITORIES)).unwrap();

        settings.set(&env, CHANNEL, "dev", false).unwrap();
        assert_eq!(settings.get(&env, CHANNEL), Ok(Value::Text("dev".into())));
        assert_eq!(repositories(), installed(Channel::Dev));
        assert_eq!(std::fs::read_to_string(&key).unwrap(), "dev key\n");

        settings.set(&env, CHANNEL, "stable", false).unwrap();
        assert_eq!(repositories(), installed(Channel::Stable));
        assert!(
            !key.exists(),
            "apk would still trust it for every repository"
        );
    }

    #[test]
    fn the_notice_is_on_until_turned_off_and_back_on() {
        static RAN: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let (env, _) = system("notify", &RAN);
        let settings = Settings::new();
        let notify = super::NOTIFY;
        assert_eq!(settings.get(&env, notify), Ok(Value::Bool(true)));
        settings.set(&env, notify, "off", false).unwrap();
        assert_eq!(settings.get(&env, notify), Ok(Value::Bool(false)));
        settings.reset(&env, notify, false).unwrap();
        assert_eq!(settings.get(&env, notify), Ok(Value::Bool(true)));
    }

    #[test]
    fn without_the_shipped_key_nothing_is_followed() {
        static RAN: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let (env, d) = system("nokey", &RAN);
        std::fs::remove_dir_all(d.join(Channel::SHIPPED_KEYS.trim_start_matches('/'))).unwrap();
        let e = Settings::new()
            .set(&env, CHANNEL, "dev", false)
            .unwrap_err();
        assert!(e.to_string().contains("alpymist-keys"), "{e}");
        assert_eq!(
            std::fs::read_to_string(d.join(REPOSITORIES)).unwrap(),
            installed(Channel::Stable)
        );
    }
}
