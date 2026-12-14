//! The base: the Alpine release a system is made of, such as `v3.24`.
//!
//! Every repository a system follows is for one Alpine release, Alpine's and
//! ours alike, and the release is a part of each address. Moving a system to
//! the next one is changing that part in all of them together, then
//! `apk upgrade --available` (ADR 0031).

/// The Alpine release this Alpymist is built on, and what the installer gives
/// a new system. `ci/build-iso.sh`, `builder/Dockerfile` and the site name it
/// too; a test here holds them to this one.
pub const BASE: &str = "v3.25";

/// The address one line of a repositories file names, without its `@tag`.
/// `None` for a blank line and for one that is commented out.
pub(crate) fn address(line: &str) -> Option<&str> {
    let mut words = line.split_whitespace();
    let first = words.next()?;
    let address = if first.starts_with('@') {
        words.next()?
    } else {
        first
    };
    (!address.starts_with('#')).then(|| address.trim_end_matches('/'))
}

/// Whether one part of an address is an Alpine release: `v3.24`.
fn release(part: &str) -> Option<(u32, u32)> {
    let (major, minor) = part.strip_prefix('v')?.split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// The base a repositories file is for: the release in its first address that
/// has one.
#[must_use]
pub fn of_repositories(text: &str) -> Option<&str> {
    text.lines()
        .filter_map(address)
        .flat_map(|a| a.split('/'))
        .find(|part| release(part).is_some())
}

/// The Alpine release after `base`.
// shortcut: takes Alpine's next release to be the next minor version, until
// there is a v4.0.
#[must_use]
pub fn next(base: &str) -> Option<String> {
    let (major, minor) = release(base)?;
    Some(format!("v{major}.{}", minor + 1))
}

/// `text` moved from one base to another: the release changed in every
/// address that names `from`, and the guest repository's line dropped, since
/// it is there for Alpine 3.24 alone (ADR 0018). Everything else is left as
/// it was.
#[must_use]
pub fn rewrite_repositories(text: &str, from: &str, to: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.lines().filter(|l| !crate::guest::is_line(l)) {
        if address(line).is_some_and(|a| a.split('/').any(|part| part == from)) {
            out.push_str(&line.replace(&format!("/{from}/"), &format!("/{to}/")));
        } else {
            out.push_str(line);
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{BASE, next, of_repositories, rewrite_repositories};
    use crate::Channel;
    use crate::guest::REPOSITORY;

    const INSTALLED: &str = "https://dl-cdn.alpinelinux.org/alpine/v3.24/main\n\
                             https://dl-cdn.alpinelinux.org/alpine/v3.24/community\n\
                             https://pkgs.alpymist.org/v3.24/alpymist\n";

    #[test]
    fn an_installed_system_says_its_base() {
        assert_eq!(of_repositories(INSTALLED), Some("v3.24"));
        assert_eq!(
            of_repositories("/media/usb/apks\n#https://x/v3.23/main\n"),
            None
        );
        assert_eq!(of_repositories("https://x/alpine/edge/main\n"), None);
    }

    #[test]
    fn the_next_release_is_the_next_minor_version() {
        assert_eq!(next("v3.24").as_deref(), Some("v3.25"));
        assert_eq!(next("v3.9").as_deref(), Some("v3.10"));
        assert_eq!(next("edge"), None);
    }

    #[test]
    fn every_line_moves_together() {
        assert_eq!(
            rewrite_repositories(INSTALLED, "v3.24", "v3.25"),
            INSTALLED.replace("v3.24", "v3.25")
        );
        // A mirror, a tag and dev are lines like any other.
        assert_eq!(
            rewrite_repositories(
                "http://mirror.example/alpine/v3.24/main/\n\
                 @dev https://dev.pkgs.alpymist.org/v3.24/alpymist\n",
                "v3.24",
                "v3.25"
            ),
            "http://mirror.example/alpine/v3.25/main/\n\
             @dev https://dev.pkgs.alpymist.org/v3.25/alpymist\n"
        );
    }

    #[test]
    fn what_is_not_for_the_old_base_is_kept() {
        let text = "/media/usb/apks\n#https://x/v3.24/main\n@edge https://x/edge/testing\n\n";
        assert_eq!(rewrite_repositories(text, "v3.24", "v3.25"), text);
    }

    /// Alpine's own Mesa does from 3.25 what the guest repository is for, and
    /// there is no guest repository for it.
    #[test]
    fn the_guest_repository_is_left_behind() {
        for line in [REPOSITORY.to_owned(), format!("@guest {REPOSITORY}/")] {
            assert_eq!(
                rewrite_repositories(&format!("{INSTALLED}{line}\n"), "v3.24", "v3.25"),
                INSTALLED.replace("v3.24", "v3.25")
            );
        }
    }

    #[test]
    fn a_moved_system_keeps_its_channel() {
        let dev = Channel::Dev.rewrite_repositories(INSTALLED);
        let moved = rewrite_repositories(&dev, "v3.24", "v3.25");
        assert_eq!(Channel::of_repositories(&moved), Some(Channel::Dev));
        assert_eq!(of_repositories(&moved), Some("v3.25"));
    }

    /// The image, the builder, the installed system and the site must all be
    /// the same Alpine release.
    #[test]
    fn what_is_not_rust_names_the_same_base() {
        let number = BASE.trim_start_matches('v');
        for (file, text, says) in [
            (
                "builder/Dockerfile",
                include_str!("../../../builder/Dockerfile"),
                format!("FROM alpine:{number}\n"),
            ),
            (
                "ci/build-iso.sh",
                include_str!("../../../ci/build-iso.sh"),
                format!("ALPINE_VERSION:-{BASE}}}"),
            ),
            (
                "ci/build-iso.sh",
                include_str!("../../../ci/build-iso.sh"),
                format!("ALPINE_BRANCH:-{number}-stable}}"),
            ),
            (
                "site/src/lib/site.ts",
                include_str!("../../../site/src/lib/site.ts"),
                format!("ALPINE_VERSION = '{BASE}'"),
            ),
            (
                "docs/manual/02-getting-started.md",
                include_str!("../../../docs/manual/02-getting-started.md"),
                format!("pkgs.alpymist.org/{BASE}/alpymist"),
            ),
        ] {
            assert!(text.contains(&says), "{file} does not say {says}");
        }
    }
}
