//! `alpymist base`: the Alpine release this system is on, and moving it to
//! the next one.
//!
//! A move replaces most of a system, so it is run by hand, says what it will
//! do and asks first (ADR 0031). Nothing is changed until every repository
//! for the new release has answered and apk has found a way there. From then
//! on it is finished, not undone: Alpine has no way back to an older release.
//!
//! The boot loader is part of it. GRUB's own files in `/boot` come from
//! `grub-install` and not from the package, and a loader older than the
//! modules the package brings may not start. Alpine leaves that to whoever
//! upgrades; here it is the last step, done the way `setup-disk` first did it.

use crate::root;
use alpymist_core::{Channel, base, guest};
use alpymist_settings::{Env, generated};
use std::error::Error;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

const APK: &str = "/sbin/apk";
const REPOSITORIES: &str = "etc/apk/repositories";
/// The repositories as they were, from when a move begins until it is done:
/// its being there is what says a move was not finished.
const BEFORE: &str = "etc/apk/repositories.before-move";
/// The repositories as they will be, to ask apk about before they are used.
const AFTER: &str = "etc/apk/repositories.after-move";
/// What must be free on `/`, in KiB: every package is downloaded before the
/// first is replaced, about a gigabyte for the desktop alone.
const ROOM: u64 = 2 * 1024 * 1024;

type Result<T> = std::result::Result<T, Box<dyn Error>>;

/// Say which Alpine release the system's repositories are for.
pub fn show(env: &Env) -> Result<()> {
    let text = read(&env.system(REPOSITORIES))?;
    println!(
        "{}",
        base::of_repositories(&text).ok_or("no repository here names an Alpine release")?
    );
    if env.system(BEFORE).exists() {
        eprintln!("a move here was not finished: run `doas alpymist base upgrade` again");
    }
    Ok(())
}

/// Move the system to the next Alpine release, or finish a move begun
/// earlier. Not root: run again through pkexec.
pub fn upgrade(env: &Env) -> Result<()> {
    if !env.is_root {
        return root::again(&["base", "upgrade"]);
    }
    let resumed = env.system(BEFORE).exists();
    if resumed {
        println!("Finishing the move that was begun earlier.");
    } else if !begin(env)? {
        println!("Nothing was changed.");
        return Ok(());
    }

    // Written again when resumed: the move may have stopped between the two.
    let before = env.system(BEFORE);
    let old = read(&before)?;
    let (_, _, new) = moved(&old)?;
    generated::replace(&env.system(REPOSITORIES), &new)?;

    let installed = env.run(&[APK, "list", "--installed"])?;
    let status = Command::new(APK)
        .args(["upgrade", "--available", "--update-cache"])
        .arg("--cache-predownload")
        .status()
        .map_err(|e| format!("{APK}: {e}"))?;
    if !status.success() {
        // Only of an apk that ended by itself: it writes down what is installed
        // last, so one that was killed may have replaced packages and not say so.
        if !resumed
            && status.code().is_some()
            && env.run(&[APK, "list", "--installed"])? == installed
        {
            generated::replace(&env.system(REPOSITORIES), &old)?;
            remove(&before)?;
            return Err(format!("apk upgrade failed ({status}); nothing was changed").into());
        }
        return Err(format!(
            "apk upgrade did not finish ({status}). Do not restart yet: \
             run `doas alpymist base upgrade` again to finish the move"
        )
        .into());
    }

    if let Err(e) = boot_loader(env) {
        return Err(format!(
            "the packages are upgraded but the boot loader is not, and this computer may \
             not start without it: {e}. Do not restart yet: put that right and run \
             `doas alpymist base upgrade` again"
        )
        .into());
    }
    // Its line went with the old release. Its key goes too: apk would still
    // trust it for every repository (ADR 0018).
    std::fs::remove_file(env.system("etc/apk/keys").join(guest::KEY)).ok();
    forget_downloads(env);
    remove(&before)?;
    println!("\nThis system is moved. Restart the computer to finish.");
    Ok(())
}

/// The release `old` is for, the one after it, and `old` moved to that.
fn moved(old: &str) -> Result<(&str, String, String)> {
    let from = base::of_repositories(old).ok_or("no repository here names an Alpine release")?;
    let to = base::next(from).ok_or_else(|| format!("no release follows {from}"))?;
    let new = base::rewrite_repositories(old, from, &to);
    Ok((from, to, new))
}

/// Check that the system can be moved, say what that does, and ask. Whether
/// the answer was yes, and the move is therefore begun.
fn begin(env: &Env) -> Result<bool> {
    let old = read(&env.system(REPOSITORIES))?;
    if Channel::of_repositories(&old).is_none() {
        return Err("this system follows no Alpymist repository; see `alpymist channel`".into());
    }
    let (from, to, new) = moved(&old)?;
    println!("This system is on Alpine {from}. Asking its repositories about {to}…");

    let after = env.system(AFTER);
    generated::replace(&after, &new)?;
    let asked = ask_apk(env, &after);
    remove(&after)?;
    let plan = asked.map_err(|e| {
        format!(
            "this system cannot be moved to {to} now, and nothing was changed. Either Alpymist \
             is not out for {to} yet, a repository here has nothing for it, or the network is \
             down:\n{e}"
        )
    })?;
    if let Some(free) = free(&env.run(&["df", "-Pk", "/"])?)
        && free < ROOM
    {
        return Err(format!(
            "the move needs {} MiB free on / and there are {}",
            ROOM / 1024,
            free / 1024
        )
        .into());
    }

    let changes = plan.lines().filter(|l| l.starts_with('(')).count();
    println!("\nMoving to Alpine {to} replaces {changes} packages and the boot loader.");
    let gone = purged(&plan);
    if !gone.is_empty() {
        println!("These are removed: {}", gone.join(", "));
    }
    print!(
        "There is no way back to {from}, so have a copy of what matters elsewhere. Save your \
         work, and keep the computer plugged in.\n\nMove to {to}? [y/N] "
    );
    std::io::stdout().flush()?;
    let mut answer = String::new();
    std::io::stdin().read_line(&mut answer)?;
    if !matches!(answer.trim(), "y" | "Y" | "yes") {
        return Ok(false);
    }
    generated::replace(&env.system(BEFORE), &old)?;
    Ok(true)
}

/// What apk says an upgrade from the repositories in `file` would do. Fails
/// when one of them does not answer, or apk finds no way there.
fn ask_apk(env: &Env, file: &Path) -> std::result::Result<String, String> {
    let file = file.to_string_lossy();
    env.run(&[APK, "update", "--repositories-file", &file])?;
    env.run(&[
        APK,
        "upgrade",
        "--available",
        "--simulate",
        "--no-progress",
        "--repositories-file",
        &file,
    ])
}

/// The packages an upgrade would remove, out of what apk says it would do.
fn purged(plan: &str) -> Vec<&str> {
    plan.lines()
        .filter_map(|l| l.split_once(") Purging ")?.1.split_whitespace().next())
        .collect()
}

/// The KiB free, out of what `df -Pk` prints.
fn free(df: &str) -> Option<u64> {
    df.lines().nth(1)?.split_whitespace().nth(3)?.parse().ok()
}

/// Install GRUB again as `setup-disk` did, for each kind of firmware it was
/// installed for: the directory of its modules in `/boot/grub` says which.
fn boot_loader(env: &Env) -> std::result::Result<(), String> {
    let modules = env.system("boot/grub");
    let mut done = false;
    for (target, firmware) in [("x86_64-efi", "x64"), ("arm64-efi", "aa64")] {
        if modules.join(target).is_dir() {
            efi(env, target, firmware)?;
            done = true;
        }
    }
    if modules.join("i386-pc").is_dir() {
        let disk = env.run(&["grub-probe", "--target=disk", "/boot"])?;
        let disk = disk.trim();
        if !disk.starts_with("/dev/") || disk.contains('\n') {
            return Err(format!("which disk /boot is on is not clear: `{disk}`"));
        }
        env.run(&[
            "grub-install",
            "--target=i386-pc",
            "--boot-directory=/boot",
            disk,
        ])?;
        done = true;
    }
    if !done {
        println!("GRUB is not what starts this computer, so its boot loader was left alone.");
    }
    Ok(())
}

/// GRUB for UEFI: its own directory, and the copy where firmware looks when
/// it remembers nothing, which is how an Alpymist disk starts. A file there
/// that is not GRUB's is someone else's, and is left alone.
fn efi(env: &Env, target: &str, firmware: &str) -> std::result::Result<(), String> {
    let partition = ["boot", "boot/efi", "efi"]
        .into_iter()
        .find(|d| env.system(d).join("EFI/alpine").is_dir())
        .ok_or("no EFI/alpine in /boot, /boot/efi or /efi")?;
    env.run(&[
        "grub-install",
        &format!("--target={target}"),
        &format!("--efi-directory=/{partition}"),
        "--bootloader-id=alpine",
        "--boot-directory=/boot",
        "--no-nvram",
    ])?;
    let efi = env.system(partition).join("EFI");
    let fallback = efi.join(format!("boot/boot{firmware}.efi"));
    if !std::fs::read(&fallback).is_ok_and(|f| is_grub(&f)) {
        return Ok(());
    }
    let mut new = fallback.clone().into_os_string();
    new.push(".new");
    let new = PathBuf::from(new);
    std::fs::copy(efi.join(format!("alpine/grub{firmware}.efi")), &new)
        .and_then(|_| std::fs::File::open(&new)?.sync_all())
        .and_then(|()| std::fs::rename(&new, &fallback))
        .map_err(|e| format!("{}: {e}", fallback.display()))
}

/// Whether a UEFI program is GRUB: every module in it names its version.
fn is_grub(program: &[u8]) -> bool {
    program.windows(7).any(|w| w == b"grub-2.")
}

/// Take away the packages that were downloaded ahead, unless this system
/// keeps a cache of them. They only take room, so failing is not a failure.
fn forget_downloads(env: &Env) {
    if env.system("etc/apk/cache").exists() {
        return;
    }
    for file in std::fs::read_dir(env.system("var/cache/apk"))
        .into_iter()
        .flatten()
        .flatten()
    {
        if file.path().extension().is_some_and(|e| e == "apk") {
            std::fs::remove_file(file.path()).ok();
        }
    }
}

fn read(path: &Path) -> std::result::Result<String, String> {
    std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))
}

fn remove(path: &Path) -> std::result::Result<(), String> {
    std::fs::remove_file(path).map_err(|e| format!("{}: {e}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::{boot_loader, forget_downloads, free, moved, purged};
    use alpymist_settings::Env;
    use std::path::PathBuf;
    use std::sync::Mutex;

    /// An empty system, and what was run on it.
    fn system(name: &str, ran: &'static Mutex<Vec<String>>) -> (Env, PathBuf) {
        let dir = std::env::temp_dir().join(format!("alpymist-base-{name}-{}", std::process::id()));
        std::fs::remove_dir_all(&dir).ok();
        let env = Env::test(&dir, true, ran);
        let root = env.root.clone();
        std::fs::create_dir_all(root.join("boot/grub")).unwrap();
        (env, root)
    }

    #[test]
    fn a_move_is_to_the_next_release() {
        let (from, to, new) = moved("https://pkgs.alpymist.org/v3.24/alpymist\n").unwrap();
        assert_eq!((from, to.as_str()), ("v3.24", "v3.25"));
        assert_eq!(new, "https://pkgs.alpymist.org/v3.25/alpymist\n");
        assert!(moved("/media/usb/apks\n").is_err());
    }

    #[test]
    fn what_apk_and_df_print_is_read() {
        let plan = "WARNING: something\n( 1/30) Purging kmod (34.2-r1)\n\
                    ( 2/30) Upgrading grub (2.14-r0 -> 2.16-r4)\nOK: 18.2 MiB in 31 packages\n";
        assert_eq!(purged(plan), ["kmod"]);
        let df = "Filesystem 1024-blocks Used Available Capacity Mounted on\n\
                  /dev/vda2 30000000 5000000 23456789 18% /\n";
        assert_eq!(free(df), Some(23_456_789));
        assert_eq!(free(""), None);
    }

    /// What `setup-disk` leaves on a UEFI machine: /boot is the EFI partition,
    /// and firmware starts the copy at EFI/boot.
    #[test]
    fn grub_is_installed_again_and_so_is_the_copy_firmware_starts() {
        static RAN: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let (env, root) = system("efi", &RAN);
        let boot = root.join("boot");
        std::fs::create_dir_all(boot.join("grub/x86_64-efi")).unwrap();
        std::fs::create_dir_all(boot.join("EFI/alpine")).unwrap();
        std::fs::create_dir_all(boot.join("EFI/boot")).unwrap();
        std::fs::write(boot.join("EFI/alpine/grubx64.efi"), "grub-2.16").unwrap();
        let fallback = boot.join("EFI/boot/bootx64.efi");

        std::fs::write(&fallback, "MZ..grub-2.14..").unwrap();
        boot_loader(&env).unwrap();
        assert_eq!(std::fs::read_to_string(&fallback).unwrap(), "grub-2.16");
        assert_eq!(
            *RAN.lock().unwrap(),
            ["grub-install --target=x86_64-efi --efi-directory=/boot \
              --bootloader-id=alpine --boot-directory=/boot --no-nvram"]
        );

        // Another system's, which is not ours to replace.
        std::fs::write(&fallback, "bootmgfw").unwrap();
        boot_loader(&env).unwrap();
        assert_eq!(std::fs::read_to_string(&fallback).unwrap(), "bootmgfw");
    }

    #[test]
    fn a_boot_loader_that_cannot_be_placed_is_an_error() {
        static RAN: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let (env, root) = system("lost", &RAN);
        boot_loader(&env).expect("not started by GRUB, so nothing to do");
        // The EFI partition is not mounted.
        std::fs::create_dir_all(root.join("boot/grub/arm64-efi")).unwrap();
        assert!(boot_loader(&env).is_err());
        // grub-probe, which says nothing here, did not name a disk.
        std::fs::remove_dir(root.join("boot/grub/arm64-efi")).unwrap();
        std::fs::create_dir_all(root.join("boot/grub/i386-pc")).unwrap();
        assert!(boot_loader(&env).is_err());
        assert!(
            !RAN.lock()
                .unwrap()
                .iter()
                .any(|c| c.starts_with("grub-install"))
        );
    }

    #[test]
    fn downloads_are_forgotten_unless_the_system_keeps_them() {
        static RAN: Mutex<Vec<String>> = Mutex::new(Vec::new());
        let (env, root) = system("cache", &RAN);
        let cache = root.join("var/cache/apk");
        std::fs::create_dir_all(&cache).unwrap();
        std::fs::write(cache.join("foot-1.apk"), "").unwrap();
        std::fs::write(cache.join("APKINDEX.1.tar.gz"), "").unwrap();
        std::fs::create_dir_all(root.join("etc/apk/cache")).unwrap();
        forget_downloads(&env);
        assert!(cache.join("foot-1.apk").exists());
        std::fs::remove_dir(root.join("etc/apk/cache")).unwrap();
        forget_downloads(&env);
        assert!(!cache.join("foot-1.apk").exists());
        assert!(cache.join("APKINDEX.1.tar.gz").exists());
    }
}
