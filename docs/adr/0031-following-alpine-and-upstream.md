# ADR 0031 — Following Alpine and upstream without being asked

**Status:** accepted · **Date:** 2026-12-01

## Context

An Alpymist system is two sets of packages: Alpine's, from
`dl-cdn.alpinelinux.org/alpine/v3.24`, and ours, from
`pkgs.alpymist.org/v3.24/alpymist`. `apk upgrade` already brings Alpine's
security fixes the day Alpine publishes them; nothing of ours stands in the
way. What does not move unless somebody moves it:

- **The crates under our programs.** `Cargo.lock` was two months behind on
  2026-12-01, with `rustix` 1.1.5 in it, which RUSTSEC-2026-0486 is about.
  Nobody was told.
- **The upstream pins.** squint was six releases behind, cliamp two, and
  DeniseUI two minor versions. The pins are real (CLAUDE.md), which is right,
  and it means each move is a person's job.
- **Our packages against Alpine's libraries.** Stable is built at a release
  and not again. Alpine keeps sonames within a branch, so this rarely breaks,
  but a stable package is never rebuilt with a fixed static dependency or a
  newer Rust until we release.
- **The images.** An ISO carries the Alpine of the day it was made, 0.6.0's
  that of 2026-10-07; 3.24.4 has been out since 2026-11-05. An install upgrades
  itself at first boot, so this is time and download, not exposure.
- **The Alpine branch.** 3.25 is at rc1. `v3.24` is written into the
  repositories' addresses, the installer, `alpymist channel`, the guest
  repository, the ISO script and the Rust pin of ADR 0005. Moving is a
  release of its own, and installed systems have to be moved with it.

The guest Mesa repository (ADR 0018) already does the second half of this for
one package: a nightly run rebuilds Alpine's current Mesa with virgl and
publishes it, and has done so green every night since October. That is the
model.

## Decision

Three tiers, by how much judgement a change needs.

### 1. Rebuilt and published with no one asking

- **Dev rebuilds weekly** as well as on every push (a `schedule` on
  `dev.yml`), so dev follows Alpine's libraries and Rust even in a quiet week.
  The build number moves; the version does not (ADR 0008).
- **Stable is respun when Alpine publishes a newer image than the last
  stable build, and at least monthly.** A respin is the released tag built
  again with a new `pkgrel`, nothing else: same source, same version, higher
  build number. `respin.yml` runs daily, compares the date in Alpine's
  `latest-releases.yaml` and the age of the latest release's newest
  successful Release run, and when one says so starts Release on the tag,
  waits for it, smoke test included, and publishes it by calling
  `publish-stable.yml` with that run. It starts Release rather than calling it
  because a called workflow numbers its builds from the caller's runs, which
  would start at 1, below every build already published (ADR 0008).
  `publish-stable.yml`'s own trigger is unchanged: a by-hand Release run
  still publishes nothing, since nothing calls it with one.
- **ISOs are rebuilt with a respin** and attached to the same GitHub release,
  replacing the old ones, so a download is never more than a month behind
  Alpine. Release does that for any run on a release's tag; a tag made before
  this decision carries a `release.yml` that does not, so its respins publish
  packages and leave its ISOs as they were.

### 2. Proposed by a bot, merged by CI

- **`cargo update` weekly**, inside the ranges the manifests declare, as a
  pull request from a scheduled `updates.yml`. It runs the whole CI and
  `cargo xtask deps`, and gets auto-merge, which merges only when CI is
  green. `LOCKED` growing fails it, on purpose: that wants a person and a
  reason.
- **Advisories daily**: `cargo audit` (installed in the job, not a
  dependency of the workspace) over `main`'s `Cargo.lock`. A finding opens
  the same pull request at once instead of waiting for the week; if
  `cargo update` cannot fix it, it opens an issue.

Merged dependency updates reach dev at once, like any merge, and stable at
the next release.
A security fix is reason enough for a patch release, which stays one
`gh release create` by hand (the release flow does not change).

### 3. Proposed by a bot, merged by a person

- **The pins.** The same weekly job asks GitHub for the latest release of
  each aport in `FETCHED` and of DeniseUI, and for each that has moved opens
  a pull request with the new `pkgver` and the `sha512sums` of the tarball it
  downloaded, and the release notes in the description. No auto-merge: a
  person reading the notes is what makes the pin a pin. A DeniseUI minor
  version is the same, with its manifest lines.
- **The Alpine branch.** When `latest-stable` names a branch newer than ours,
  the job opens an issue with the checklist below, not a pull request.
  Moving branch is a version of ours, decided by hand, and comes with:
  - every `v3.24` in the code moved together (one constant in
    `alpymist-core`, which the installer, `channel` and `guest` read, would
    make this one line; today it is eight files),
  - the Rust pin of ADR 0005 and `rust-toolchain.toml` moved to the new
    branch's Rust,
  - the guest Mesa repository's branch moved, and its nightly run green,
  - a new repository path for stable and dev, with the old one kept and
    still respun until the old branch's end of life,
  - a command beside `alpymist channel` that moves a system's
    `/etc/apk/repositories` from one branch to the next, run by hand and
    offered by Settings, never automatically: moving a branch is
    `apk upgrade --available` and can replace most of a system.

## As built

- The respin was first written to also watch Alpine's `APKINDEX` for a
  security update to a library our packages link. It does not: the image date
  and the month are what it reads, which catches point releases, and Alpine's
  own packages reach systems from Alpine's mirrors without us anyway.
- A respin rebuilds only our own packages. squint, validity-fprintd, cliamp
  and `alpymist-keys` keep their own version and `-r0` (CLAUDE.md), and
  `cargo xtask publish` keeps a file already published under the same name,
  so theirs on stable change only when their version does.
- `updates.yml` opens its pull requests as a GitHub App of ours, Alpymist
  Updates, with a token made for each run by `actions/create-github-app-token`.
  It was first written to use the workflow's own token and start CI on the
  branch itself; on its first run GitHub held the pull request's CI for
  approval, since `github-actions[bot]` had opened it, and did not count the
  run it started for the required check. A merge made with that token would
  also have started no Dev run. The app may write the repository's contents
  and pull requests and nothing else; its client ID is the variable
  `UPDATES_APP_CLIENT_ID`, its key the secret `UPDATES_APP_KEY`.
- `ci/bump-aport.sh` is the move of a pin, by hand or by the bot: the
  `pkgver` and the sha512 of each remote source as it downloads.

## Consequences

- Alpine's security fixes keep reaching systems the way they do now, and
  ours follow within a week without anyone remembering to.
- Two scheduled workflows and a respin path are more CI to keep green. A red
  scheduled run with nobody looking is the failure mode, so each opens an
  issue when it fails rather than leaving a red badge.
- Stable can change without a release. A respin is the same source, so the
  release notes stay true; `alpymist about` already shows the build number,
  which is how to tell two builds apart.
- The pins stay real, and stay a person's job; the bot only does the typing.

## Not decided here

- Whether to move to 3.25 as soon as it is final, or wait for 3.25.1 as many
  distributions do. Hyprland is 0.54.3 in both, so nothing on the desktop
  forces either.
- Renovate or Dependabot instead of our own `updates.yml`. Either is a
  third-party app with write access to the repository; a short workflow of
  our own with `cargo update` and `gh` does the same and keeps ADR 0002's
  supply chain as it is.

## Addendum, 2026-12-14: Rust

Rust joins the second tier, proposed by a bot and merged by CI. `updates.yml`
asks every day for the latest stable version and moves `rust-toolchain.toml`
to it ([ADR 0005](0005-alpine-324-base.md)'s addendum of the same day). A
clippy lint that is new and fires leaves the pull request red for a person.
Moving the Alpine branch no longer moves Rust, so that line has left its
checklist. The app needs no new permission: the workflows name no version,
and changing one of them is something it may not do.

## Addendum, 2026-12-14: how a system is moved

Alpine 3.25.0 came out on 2026-12-03, and the move to it settles what was left
open above.

- **On 3.25.0, without waiting for 3.25.1.** Alpine supports a branch's
  `community` only until the next stable release, and Hyprland and LibreWolf
  are in it. From that day v3.24's `community` is past its support, though
  `main` has until 2028-06-01, and no 3.25.1 is announced.
- **The command is `alpymist base upgrade`**, and Settings › Updates › Next
  Alpine release opens it in a terminal. It goes to the next minor release and
  names none: what says that Alpymist is out for it is our repository
  answering at the new address. So a release of ours need not know the one
  after it.
- **It checks, then asks, then does not go back.** Before it asks, apk has read
  every repository at its new address and found a way there. The old
  `/etc/apk/repositories` is kept beside it until the end, and its being there
  is how an interrupted move is found and finished. An upgrade that fails
  before it has changed a package puts the old file back.
- **It installs GRUB again.** A branch can bring a newer GRUB, as 3.25 brings
  2.16 after 2.14. The package replaces the modules and leaves what
  `grub-install` put in `/boot`, and warns that the two together may not
  start. The command repeats what `setup-disk` did: `grub-install` for each
  firmware it finds installed, then the copy at `EFI/boot` that firmware
  starts. Alpine's `/etc/grub-autoinstall` is not used for this: it runs as
  `grub` is upgraded, before `grub-efi` or `grub-bios` has brought the modules
  (seen with apk 3.0.12).
- **It has to come from the old branch.** A system on v3.24 is only offered
  what v3.24's repository has. So the command is in a release of ours on
  v3.24, and the release on v3.25 is the one after it.
- **The code has one constant**, `BASE` in `alpymist-core`. What is not Rust
  names the release too, and a test there fails when one of them differs.

## Addendum, 2026-12-14: two Alpine releases at once

Systems move when their owner says so, so for a time some are on v3.24 and some
on v3.25, and both have to be served.

- **A publish replaces one Alpine release's packages and carries the others
  over.** Each publish force-pushes the whole site, and it used to hold only
  what that publish brought: the first one for v3.25 would have taken v3.24's
  away, and with it `apk upgrade` on every system still there. Which release a
  run is for is read from `ci/build-iso.sh` at the run's commit, and not from
  the code that publishes, which is always main's.
- **Respin looks at the latest release, and then at the last one made for each
  older Alpine release** until Alpine stops maintaining it, by the date in its
  `releases.json`: 0.6.4 for v3.24 until 2028-06-01. It starts one a day, the
  latest first.
- **An older line gets respins and no fixes.** A respin is the same source. A
  fix of ours for v3.24 would take a release made from a branch, whose commits
  are not on main, and `publish` refuses that. Moving is what brings fixes.
- **Dev has one line.** Main is on v3.25, so dev's v3.24 packages stay as the
  last push before the move left them: enough for a system there to run
  `alpymist base upgrade`, which is all it is for.
- **The last release on the old base goes first.** The move is merged only once
  0.6.4, with the command in it, is on stable.
