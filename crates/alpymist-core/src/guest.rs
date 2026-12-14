//! Guest graphics, which ended with Alpine 3.24.
//!
//! Alpine built Mesa without `virgl`, the driver for virtio-gpu's 3D, until
//! 3.25, and a second repository carried one with it for Alpymist in a virtual
//! machine (ADR 0018). Alpine's own has it now. What is left is how to
//! recognise that repository, so that a system moved from 3.24 stops
//! following it.

/// The line `/etc/apk/repositories` had for it, on Alpine 3.24 and no other.
pub const REPOSITORY: &str = "https://guest.pkgs.alpymist.org/v3.24/guest";

/// The public key its index is signed with, in `/etc/apk/keys` only while a
/// system follows it, because apk trusts every key there for every
/// repository.
pub const KEY: &str = "alpymist-guest-2026.rsa.pub";

/// Whether one line of a repositories file names it, and is not commented out.
pub(crate) fn is_line(line: &str) -> bool {
    crate::base::address(line) == Some(REPOSITORY)
}
