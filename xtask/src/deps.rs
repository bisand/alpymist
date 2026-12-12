//! What the workspace depends on that is not ours.
//!
//! As little as possible, from crates.io, and well known (ADR 0023). That was
//! a habit; this makes it a check. `deps` fails when a locked package comes
//! from anywhere but crates.io, when a manifest names a third-party crate
//! that [`ALLOWED`] does not, when [`ALLOWED`] names one nothing uses any
//! more, when a member gives a crate a version of its own and not the
//! workspace's, and when the packages compile more third-party crates than
//! [`SHIPPED`]. So a new dependency is an edit here, with its reason beside
//! it, and not a side effect of another change.
//!
//! Both files are read a line at a time. `Cargo.lock` is written by cargo and
//! the manifests by us, and a TOML parser would be a dependency of the check
//! on dependencies. What the packages compile is cargo's to say, and
//! `cargo tree` says it.

use crate::error::{Context, Result, bail, ensure};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Where every third-party package has to come from.
const CRATES_IO: &str = "registry+https://github.com/rust-lang/crates.io-index";

/// The crates that are ours though they are not in this workspace: Denise,
/// from `bisand/denise`. Named one by one, since a prefix is anybody's to
/// publish under.
const OURS: [&str; 10] = [
    "denise",
    "denise-drm",
    "denise-evdev",
    "denise-fbdev",
    "denise-layout",
    "denise-macos",
    "denise-render",
    "denise-text",
    "denise-ui",
    "denise-winit",
];

/// Every third-party crate a manifest in this workspace may name, and what it
/// is for. Adding a line is the review: say why nothing of ours, and nothing
/// already here, does the job. Those with an issue beside them are to go.
const ALLOWED: [(&str, &str); 19] = [
    (
        "bytemuck",
        "a picture's pixels as the bytes that are sent, without unsafe",
    ),
    ("clap", "the command line, and what completion is made from"),
    (
        "flate2",
        "apk's and Flathub's gzipped indexes, in pure Rust",
    ),
    (
        "jpeg-encoder",
        "the boot menu's picture, at package build time",
    ),
    ("libloading", "opening libEGL at run time for that probe"),
    (
        "png",
        "the wallpaper, the store's icons, and every snapshot",
    ),
    ("quick-xml", "Flathub's AppStream catalogue"),
    ("rustix", "system calls std does not reach, without unsafe"),
    ("serde", "every settings file and every JSON answer"),
    ("serde_json", "Hyprland's answers, and the programs' own"),
    (
        "signal-hook",
        "a signal handler on a bare console, without unsafe",
    ),
    ("toml", "every settings file"),
    ("wayland-client", "the Wayland protocol itself"),
    (
        "wayland-protocols",
        "windows, the session lock, cursor shapes",
    ),
    (
        "wayland-protocols-wlr",
        "layer surfaces: the menu and popups",
    ),
    ("xkbcommon", "what a key means, from libxkbcommon"),
    ("zeroize", "a password wiped from memory once handed on"),
    ("zune-core", "zune-jpeg's options"),
    ("zune-jpeg", "decoding the boot picture, in pure Rust"),
];

/// How many third-party crates the packages may compile: every version of
/// every crate that `ci/build-programs.sh`'s groups build, with their
/// features, for any of [`TARGETS`], build scripts and proc-macros among
/// them. What the desktop preview and other platforms lock is not counted;
/// it is never built for a machine. When it shrinks, bring it down.
///
/// 94 in December 2026, linux-raw-sys and `miniz_oxide` each in two versions.
const SHIPPED: usize = 94;

/// What the packages are built for.
const TARGETS: [&str; 2] = ["aarch64-unknown-linux-musl", "x86_64-unknown-linux-musl"];

/// The script the packages build their programs with, and so what ships.
const BUILD_PROGRAMS: &str = "ci/build-programs.sh";

/// Check the workspace at `root` against all of the above.
pub fn deps(root: &Path) -> Result<()> {
    let manifest = read(&root.join("Cargo.toml"))?;
    let mut members = BTreeSet::new();
    let mut named: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (name, _) in dependencies(&manifest) {
        named.entry(name).or_default().push("Cargo.toml".to_owned());
    }
    let mut apart = Vec::new();
    for dir in workspace_members(&manifest) {
        let text = read(&root.join(&dir).join("Cargo.toml"))?;
        let package =
            package_name(&text).with_context(|| format!("{dir}/Cargo.toml names no package"))?;
        for (name, shared) in dependencies(&text) {
            if !shared {
                apart.push((name.clone(), package.clone()));
            }
            named.entry(name).or_default().push(package.clone());
        }
        members.insert(package);
    }
    ensure!(!members.is_empty(), "Cargo.toml lists no workspace members");

    let locked = locked(&read(&root.join("Cargo.lock"))?);
    let third_party = locked.iter().filter(|p| p.source.is_some()).count();
    let mut wrong = problems(&members, &named, &locked);
    // One version of each, written once: a member that writes its own is how
    // two of them end up in the lockfile.
    for (name, package) in apart {
        if !members.contains(&name) {
            wrong.push(format!(
                "{package} gives {name} a version of its own; declare it in \
                 [workspace.dependencies] and name it with `workspace = true`"
            ));
        }
    }
    let shipped = shipped(root, &members)?;
    if shipped.len() > SHIPPED {
        wrong.push(format!(
            "the packages compile {} third-party crates, and {SHIPPED} is the most they \
             may; take the new ones out, or raise SHIPPED in xtask/src/deps.rs and say why",
            shipped.len()
        ));
    }
    if !wrong.is_empty() {
        bail!("{}\nsee docs/adr/0023-dependencies.md", wrong.join("\n"));
    }

    let direct = named
        .keys()
        .filter(|n| !members.contains(*n) && !OURS.contains(&n.as_str()))
        .count();
    println!(
        "{direct} third-party crates named, {} compiled into the packages, \
         {third_party} locked, all from crates.io",
        shipped.len()
    );
    if shipped.len() < SHIPPED {
        println!(
            "SHIPPED in xtask/src/deps.rs is {SHIPPED}; it can come down to {}",
            shipped.len()
        );
    }
    Ok(())
}

/// Every third-party crate, as its name and version, that the packages'
/// builds compile for any of [`TARGETS`].
fn shipped(root: &Path, members: &BTreeSet<String>) -> Result<BTreeSet<String>> {
    let script = read(&root.join(BUILD_PROGRAMS))?;
    let mut out = BTreeSet::new();
    for group in groups(&script)? {
        for target in TARGETS {
            let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
            let tree = std::process::Command::new(cargo)
                .current_dir(root)
                .args(["tree", "--locked", "--prefix", "none", "-e", "normal,build"])
                .args(["--target", target])
                .args(&group)
                .output()
                .context("running cargo tree")?;
            ensure!(
                tree.status.success(),
                "cargo tree --target {target} {} failed:\n{}",
                group.join(" "),
                String::from_utf8_lossy(&tree.stderr)
            );
            out.extend(
                compiled(&String::from_utf8_lossy(&tree.stdout))
                    .filter(|(name, _)| !members.contains(name) && !OURS.contains(&name.as_str()))
                    .map(|(name, version)| format!("{name} {version}")),
            );
        }
    }
    Ok(out)
}

/// The arguments each of `build-programs.sh`'s groups is built with: its
/// packages, and the console's features.
fn groups(script: &str) -> Result<[Vec<String>; 2]> {
    let words = |var: &str| {
        shell_words(script, var).with_context(|| format!("{BUILD_PROGRAMS} sets no {var}"))
    };
    let packages = |var: &str| -> Result<Vec<String>> {
        Ok(words(var)?
            .into_iter()
            .flat_map(|p| ["-p".to_owned(), p])
            .collect())
    };
    let mut console = words("BARE")?;
    console.extend(packages("CONSOLE")?);
    Ok([packages("DESKTOP")?, console])
}

/// The words of `VAR="…"` in a shell script, the value spanning lines or not.
fn shell_words(script: &str, var: &str) -> Option<Vec<String>> {
    let script = format!("\n{script}");
    let (_, after) = script.split_once(&format!("\n{var}=\""))?;
    let (value, _) = after.split_once('"')?;
    Some(value.split_whitespace().map(str::to_owned).collect())
}

/// The crates in `cargo tree --prefix none`'s output, as name and version.
fn compiled(tree: &str) -> impl Iterator<Item = (String, String)> + '_ {
    tree.lines().filter_map(|line| {
        let mut words = line.split_whitespace();
        let name = words.next()?;
        let version = words.next()?.strip_prefix('v')?;
        Some((name.to_owned(), version.to_owned()))
    })
}

/// Everything that breaks the rule, each as a line to print.
fn problems(
    members: &BTreeSet<String>,
    named: &BTreeMap<String, Vec<String>>,
    locked: &[Locked],
) -> Vec<String> {
    let mut wrong = Vec::new();
    for package in locked {
        match &package.source {
            Some(source) if source != CRATES_IO => wrong.push(format!(
                "{} {} is locked from {source}, not from crates.io",
                package.name, package.version
            )),
            // No source is a path: a member, or something outside the
            // workspace that no registry vouches for.
            None if !members.contains(&package.name) => wrong.push(format!(
                "{} {} is locked from a path outside the workspace",
                package.name, package.version
            )),
            _ => {}
        }
    }
    let allowed = |name: &str| ALLOWED.iter().any(|(n, _)| *n == name);
    for (name, by) in named {
        if !members.contains(name) && !OURS.contains(&name.as_str()) && !allowed(name) {
            wrong.push(format!(
                "{name} is named by {} and is not in ALLOWED in xtask/src/deps.rs; \
                 a new dependency is added there, with its reason",
                by.join(", ")
            ));
        }
    }
    for (name, _) in ALLOWED {
        if !named.contains_key(name) {
            wrong.push(format!(
                "{name} is in ALLOWED in xtask/src/deps.rs and nothing names it; take it out"
            ));
        }
    }
    wrong
}

/// One `[[package]]` of `Cargo.lock`.
#[derive(Debug, Default, PartialEq)]
struct Locked {
    name: String,
    version: String,
    /// Where it comes from; a path dependency has none.
    source: Option<String>,
}

/// The packages `Cargo.lock` holds.
fn locked(lock: &str) -> Vec<Locked> {
    let mut out: Vec<Locked> = Vec::new();
    for line in lock.lines() {
        if line == "[[package]]" {
            out.push(Locked::default());
        } else if let Some(package) = out.last_mut() {
            if let Some(v) = quoted(line, "name = ") {
                package.name = v;
            } else if let Some(v) = quoted(line, "version = ") {
                package.version = v;
            } else if let Some(v) = quoted(line, "source = ") {
                package.source = Some(v);
            }
        }
    }
    out
}

/// The directories under `members = [ … ]` in the workspace's manifest.
fn workspace_members(manifest: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in manifest.lines() {
        if line.starts_with("members = [") {
            inside = true;
        }
        if inside {
            out.extend(line.split('"').skip(1).step_by(2).map(str::to_owned));
            if line.trim_end().ends_with(']') {
                break;
            }
        }
    }
    out
}

/// The `name` under `[package]`.
fn package_name(manifest: &str) -> Option<String> {
    let mut table = "";
    for line in manifest.lines() {
        if let Some(name) = header(line) {
            table = name;
        } else if table == "package"
            && let Some(name) = quoted(line, "name = ")
        {
            return Some(name);
        }
    }
    None
}

/// Every crate a manifest names as a dependency of any kind: plain, dev and
/// build, for every target, and the workspace's own table. By the name the
/// registry knows it by, where a `package =` gives it another; and with it,
/// whether it is taken from the workspace's table with `workspace = true`.
fn dependencies(manifest: &str) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    let mut inside = false;
    for line in manifest.lines() {
        if let Some(table) = header(line) {
            // `[dependencies.name]`, a dependency with a table to itself.
            let own = KINDS
                .iter()
                .find_map(|kind| table.strip_prefix(kind)?.strip_prefix('.'));
            if let Some(name) = own {
                out.push((name.to_owned(), false));
            }
            inside = KINDS
                .iter()
                .any(|kind| table == *kind || table.ends_with(&format!(".{kind}")));
            continue;
        }
        if !inside {
            continue;
        }
        // A key starts its line; what continues an array does not.
        let key: String = line
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_' || *c == '-')
            .collect();
        let rest = line[key.len()..].trim_start();
        if key.is_empty() || !(rest.starts_with('=') || rest.starts_with('.')) {
            continue;
        }
        let renamed = rest
            .split_once("package = \"")
            .and_then(|(_, after)| after.split('"').next());
        let shared = rest.starts_with(".workspace")
            || rest
                .split_once("workspace")
                .is_some_and(|(_, after)| after.trim_start().starts_with("= true"));
        out.push((renamed.map_or(key, str::to_owned), shared));
    }
    out
}

/// The tables a dependency is declared in.
const KINDS: [&str; 3] = ["dependencies", "dev-dependencies", "build-dependencies"];

/// The name in a `[table]` line.
fn header(line: &str) -> Option<&str> {
    line.trim_end().strip_prefix('[')?.strip_suffix(']')
}

/// The text between the quotes of `key = "…"`.
fn quoted(line: &str, key: &str) -> Option<String> {
    Some(
        line.strip_prefix(key)?
            .trim()
            .strip_prefix('"')?
            .strip_suffix('"')?
            .to_owned(),
    )
}

fn read(path: &Path) -> Result<String> {
    std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::{
        ALLOWED, CRATES_IO, Locked, OURS, compiled, dependencies, deps, groups, locked,
        package_name, problems, workspace_members,
    };
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::Path;

    /// The check CI runs, on the workspace this is built from: a dependency
    /// added without a line here fails the tests as well.
    #[test]
    fn the_workspace_passes() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        if let Err(e) = deps(&root) {
            panic!("{e}");
        }
    }

    #[test]
    fn the_lists_are_in_order_and_name_nothing_twice() {
        assert!(ALLOWED.windows(2).all(|w| w[0].0 < w[1].0));
        assert!(OURS.windows(2).all(|w| w[0] < w[1]));
        assert!(ALLOWED.iter().all(|(name, _)| !OURS.contains(name)));
    }

    const MANIFEST: &str = r#"[package]
name = "alpymist-lock"
version.workspace = true

[features]
default = ["window"]
window = [
    "dep:denise",
]

[dependencies]
# A comment = not a dependency.
alpymist-core = { workspace = true }
denise.workspace = true
toml = { version = "0.9", default-features = false, features = [
    "parse",
] }
other = { package = "real-name", version = "1" }

[target.'cfg(target_os = "linux")'.dependencies]
nix = "0.29"

[dev-dependencies]
png = "0.17"

[build-dependencies.cc]
version = "1"

[lints]
workspace = true
"#;

    #[test]
    fn every_kind_of_dependency_is_found_and_nothing_else() {
        let found = dependencies(MANIFEST);
        let names: Vec<&str> = found.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(
            names,
            [
                "alpymist-core",
                "denise",
                "toml",
                "real-name",
                "nix",
                "png",
                "cc"
            ]
        );
        // Only the first two are taken from the workspace's table.
        let shared: Vec<bool> = found.iter().map(|(_, shared)| *shared).collect();
        assert_eq!(shared, [true, true, false, false, false, false, false]);
        assert_eq!(package_name(MANIFEST).as_deref(), Some("alpymist-lock"));
    }

    #[test]
    fn the_workspace_table_counts_and_its_members_are_read() {
        let root = "[workspace]\nresolver = \"3\"\nmembers = [\n    \"crates/a\",\n    \
                    \"xtask\",\n]\n\n[workspace.package]\nversion = \"0.1.0\"\n\n\
                    [workspace.dependencies]\na = { path = \"crates/a\" }\nserde = \"1\"\n\n\
                    [profile.release]\nlto = true\n";
        assert_eq!(workspace_members(root), ["crates/a", "xtask"]);
        let names: Vec<String> = dependencies(root).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["a", "serde"]);
    }

    const LOCK: &str = "version = 4\n\n[[package]]\nname = \"alpymist\"\nversion = \"0.3.4\"\n\
                        dependencies = [\n \"serde\",\n]\n\n[[package]]\nname = \"serde\"\n\
                        version = \"1.0.0\"\n\
                        source = \"registry+https://github.com/rust-lang/crates.io-index\"\n\
                        checksum = \"00\"\n";

    #[test]
    fn a_locked_package_is_its_name_version_and_source() {
        assert_eq!(
            locked(LOCK),
            [
                Locked {
                    name: "alpymist".into(),
                    version: "0.3.4".into(),
                    source: None,
                },
                Locked {
                    name: "serde".into(),
                    version: "1.0.0".into(),
                    source: Some(CRATES_IO.into()),
                },
            ]
        );
    }

    /// A workspace of one member naming every allowed crate, so that only
    /// what a test adds is wrong with it.
    fn workspace() -> (BTreeSet<String>, BTreeMap<String, Vec<String>>) {
        let members = BTreeSet::from(["alpymist".to_owned()]);
        let named = ALLOWED
            .iter()
            .map(|(name, _)| ((*name).to_owned(), vec!["alpymist".to_owned()]))
            .collect();
        (members, named)
    }

    fn package(name: &str, source: Option<&str>) -> Locked {
        Locked {
            name: name.into(),
            version: "1.0.0".into(),
            source: source.map(str::to_owned),
        }
    }

    #[test]
    fn crates_io_and_the_members_are_all_that_may_be_locked() {
        let (members, named) = workspace();
        let lock = [
            package("alpymist", None),
            package("serde", Some(CRATES_IO)),
            package("forked", Some("git+https://example.com/forked#abc")),
            package("mirrored", Some("registry+https://example.com/index")),
            package("beside", None),
        ];
        let wrong = problems(&members, &named, &lock);
        assert_eq!(wrong.len(), 3, "{wrong:#?}");
        assert!(wrong[0].starts_with("forked 1.0.0 is locked from git+"));
        assert!(wrong[1].starts_with("mirrored 1.0.0 is locked from registry+https://example"));
        assert!(wrong[2].starts_with("beside 1.0.0 is locked from a path outside"));
    }

    #[test]
    fn a_crate_not_on_the_list_is_refused_and_ours_are_not() {
        let (members, mut named) = workspace();
        named.insert("left-pad".into(), vec!["alpymist".into()]);
        named.insert("denise".into(), vec!["alpymist".into()]);
        named.insert("alpymist".into(), vec!["Cargo.toml".into()]);
        // A name that only starts as ours do is not ours.
        named.insert("denise-extras".into(), vec!["alpymist".into()]);
        let wrong = problems(&members, &named, &[]);
        assert_eq!(wrong.len(), 2, "{wrong:#?}");
        assert!(wrong[0].starts_with("denise-extras is named by alpymist"));
        assert!(wrong[1].starts_with("left-pad is named by alpymist"));
    }

    #[test]
    fn the_groups_are_built_as_the_script_builds_them() {
        let script = "set -eu\n\nDESKTOP=\"\n\talpymist\n\talpymist-menu\n\"\n\
                      CONSOLE=\"\n\talpymist-greeter\n\"\n\
                      # How the console programs are built.\n\
                      BARE=\"--no-default-features --features drm\"\n";
        let [desktop, console] = groups(script).unwrap();
        assert_eq!(desktop, ["-p", "alpymist", "-p", "alpymist-menu"]);
        assert_eq!(
            console,
            [
                "--no-default-features",
                "--features",
                "drm",
                "-p",
                "alpymist-greeter"
            ]
        );
        let gone = groups("DESKTOP=\"alpymist\"\nBARE=\"\"\n")
            .unwrap_err()
            .to_string();
        assert!(gone.contains("sets no CONSOLE"), "{gone}");
    }

    #[test]
    fn a_tree_line_is_a_crate_and_its_version() {
        let tree = "alpymist-menu v0.6.1 (/src/crates/alpymist-menu)\nserde v1.0.230\n\
                    serde_derive v1.0.230 (proc-macro)\nlibc v0.2.191 (*)\n\n\
                    [build-dependencies]\n";
        let found: Vec<(String, String)> = compiled(tree).collect();
        let found: Vec<(&str, &str)> = found
            .iter()
            .map(|(n, v)| (n.as_str(), v.as_str()))
            .collect();
        assert_eq!(
            found,
            [
                ("alpymist-menu", "0.6.1"),
                ("serde", "1.0.230"),
                ("serde_derive", "1.0.230"),
                ("libc", "0.2.191"),
            ]
        );
    }

    #[test]
    fn a_crate_no_longer_used_has_to_leave_the_list() {
        let (members, mut named) = workspace();
        named.remove("zeroize");
        let wrong = problems(&members, &named, &[]);
        assert_eq!(wrong.len(), 1, "{wrong:#?}");
        assert!(wrong[0].starts_with("zeroize is in ALLOWED"));
    }
}
