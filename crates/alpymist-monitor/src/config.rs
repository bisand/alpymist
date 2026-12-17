//! What the bar shows beside the icons.
//!
//! One small TOML file, `$XDG_CONFIG_HOME/alpymist/monitor.toml`, which the
//! popups write and anyone may edit. A missing file, or a missing key, is the
//! default: the icons alone. A file that does not parse is reported and the
//! defaults used.

use serde::Deserialize;
use std::path::PathBuf;

/// Beside the processor and memory icons.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct System {
    /// How busy the processor is, `23%`.
    pub processor: bool,
    /// Its temperature, `52°`.
    pub temperature: bool,
    /// How much memory is used, `41%`.
    pub memory: bool,
}

/// Beside the network icon.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Network {
    /// Bytes a second coming in.
    pub download: bool,
    /// Bytes a second going out.
    pub upload: bool,
}

/// The whole file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Config {
    /// The processor and memory.
    pub system: System,
    /// The network.
    pub network: Network,
}

/// Where the file is.
#[must_use]
pub fn path() -> Option<PathBuf> {
    let base = std::env::var_os("XDG_CONFIG_HOME")
        .filter(|d| !d.is_empty())
        .map(PathBuf::from)
        .or_else(|| {
            std::env::var_os("HOME")
                .filter(|d| !d.is_empty())
                .map(|h| PathBuf::from(h).join(".config"))
        })?;
    Some(base.join("alpymist").join("monitor.toml"))
}

impl Config {
    /// Parse a file's text.
    ///
    /// # Errors
    /// When it is not TOML, or names something unknown.
    pub fn parse(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }

    /// Read the user's file; no file is the defaults.
    ///
    /// # Errors
    /// The file does not parse.
    pub fn read() -> Result<Self, String> {
        let Some(path) = path() else {
            return Ok(Self::default());
        };
        match std::fs::read_to_string(&path) {
            Ok(text) => Self::parse(&text).map_err(|e| format!("{}: {e}", path.display())),
            Err(_) => Ok(Self::default()),
        }
    }

    /// Read the user's file, or the defaults. A file that does not parse is
    /// reported on stderr.
    #[must_use]
    pub fn load() -> Self {
        Self::read().unwrap_or_else(|e| {
            eprintln!("alpymist-monitor: {e}");
            Self::default()
        })
    }

    /// The file's text.
    #[must_use]
    pub fn to_toml(&self) -> String {
        let Self { system, network } = self;
        format!(
            "# Alpymist monitor: what the bar shows beside its icons. The\n\
             # processor and network popups write this file; edit it too.\n\
             \n\
             [system]\n\
             processor = {}\n\
             temperature = {}\n\
             memory = {}\n\
             \n\
             [network]\n\
             download = {}\n\
             upload = {}\n",
            system.processor, system.temperature, system.memory, network.download, network.upload,
        )
    }

    /// Write the user's file, atomically.
    ///
    /// # Errors
    /// No home, or the file could not be written.
    pub fn save(&self) -> Result<(), String> {
        let path = path().ok_or("there is no home directory")?;
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        }
        let temporary = path.with_extension("toml.new");
        std::fs::write(&temporary, self.to_toml())
            .and_then(|()| std::fs::rename(&temporary, &path))
            .map_err(|e| format!("could not save {}: {e}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::Config;

    #[test]
    fn what_is_written_reads_back() {
        let mut c = Config::default();
        c.system.temperature = true;
        c.network.upload = true;
        assert_eq!(Config::parse(&c.to_toml()).unwrap(), c);
    }

    #[test]
    fn an_empty_file_is_the_icons_alone_and_a_typo_is_an_error() {
        assert_eq!(Config::parse("").unwrap(), Config::default());
        assert!(!Config::default().system.processor);
        assert!(Config::parse("[system]\nprocesor = true\n").is_err());
    }
}
