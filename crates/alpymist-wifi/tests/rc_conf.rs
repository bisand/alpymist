//! What `desktop/rc.conf.d/alpymist-dbus.conf` gives `OpenRC`'s services.

use std::process::Command;

/// Whether the service `name` gets a `start_post` from the file.
fn waits(name: &str) -> bool {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../desktop/rc.conf.d/alpymist-dbus.conf"
    );
    Command::new("sh")
        .args(["-euc", ". \"$1\"; command -v start_post", "sh", file])
        .env("RC_SVCNAME", name)
        .output()
        .expect("sh runs")
        .status
        .success()
}

/// `OpenRC` reads the file for every service there is.
#[test]
fn only_the_message_bus_is_waited_for() {
    assert!(waits("dbus"));
    assert!(!waits("iwd"));
    assert!(!waits("greetd"));
}
