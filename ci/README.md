# CI

Seven workflows:

- **CI** (`.github/workflows/ci.yml`): `cargo fmt --check`, clippy with
  `-D warnings`, and the tests, on every push to `main` and every pull request.
  A couple of minutes.
- **Packages** (`.github/workflows/packages.yml`): every Alpymist package for
  x86_64 and aarch64, on native runners, for one channel. Not run on its own:
  the next two call it.
- **Release** (`.github/workflows/release.yml`): what a release is made of,
  built when a GitHub release is published. Stable packages, then an ISO for
  each architecture from exactly those packages, with the x86_64 one booted in
  QEMU with KVM to assert what the probe reports of Hyprland. The ISOs and their `.sha256` files
  are attached to the release, which is where to download them. Publish to
  stable then takes the packages from that run. "Run workflow" in the Actions
  tab runs the same builds without a release, keeping everything as
  artifacts, to try a change before releasing it — those runs do not publish.
- **Dev** (`.github/workflows/dev.yml`): dev packages on every push to `main`,
  signed and published to `dev.pkgs.alpymist.org` by CI. No ISO.
- **Publish to stable** (`.github/workflows/publish-stable.yml`): signs and
  publishes the stable index after a Release run that came from a published
  release. Separate from Release because `cargo xtask publish` refuses a run
  that has not concluded, and a job cannot wait for its own run.
- **Site** (`.github/workflows/site.yml`): alpymist.org.
- **Respin** (`.github/workflows/respin.yml`): daily, decides whether stable
  is due to be built again from the latest release's tag — Alpine has a newer
  image than the last build, or that build is a month old — and if so starts
  Release on the tag, waits for it and publishes it through Publish to stable.
  Same version, new build number (ADR 0031, ADR 0008's addendum).
- **Updates** (`.github/workflows/updates.yml`): daily. `cargo update` as a
  pull request that merges itself when CI is green, on Sundays or at once on
  a `cargo audit` advisory; a pull request for each newer upstream release of
  squint, skuff, validity-fprintd, cliamp or DeniseUI's minor version, for a person
  to merge (`ci/bump-aport.sh` does the move); an issue when Alpine has a
  newer branch than ours. Any failure opens an issue. Its branches and pull
  requests are the Alpymist Updates app's (variable `UPDATES_APP_CLIENT_ID`,
  secret `UPDATES_APP_KEY`), so they get CI, and their merges a Dev run, like
  anyone's.

Dev also runs every Monday with no push, so it follows Alpine's libraries.

squint, skuff, validity-fprintd and cliamp are built from pinned upstream releases. Each is
kept in the Actions cache under a key of its aport and the builder, and built
again only when one of those changes, or at least once a month so it follows
Alpine's libraries.

The dev channel also keeps cargo's registry and target directory between
runs, so the 280 or so crates that are other people's are compiled once and
not on every push. The key is the compiler's version, `Cargo.lock` and the
builder, with no fallback: change any of them and the next run builds from
nothing and saves that. Only third-party crates are kept; the workspace's own
are pruned before the cache is saved, and are compiled every run anyway.
**Release keeps nothing**: what stable ships is compiled from source in the
run that builds it. To throw the kept crates away, bump `cargo-dev-v2` in
`.github/workflows/packages.yml`.

The first-party packages are packaged one after another, but their programs
are built a group at a time: `ci/build-programs.sh` builds every program of a
group in one cargo run, each package's `build()` calls it, and so the first
package of a group builds them all and the rest find theirs built. All of it
from one copy of the workspace and into one cargo target directory, since
cargo knows a workspace crate by its path. One run is what lets the links,
which are most of the time under the release profile's full LTO and take a
core each, go side by side. There are two groups: `console`, the greeter, the
installer and the splash, built without default features so nothing of the
desktop's window backend is linked into them, and `desktop`, everything else.
Within a group cargo gives a crate the features of every package there, not
of one alone, so the package build no longer catches a crate that only
compiles with a feature a neighbour turns on; CI does, with
`ci/build-programs.sh alone`, which checks each package by itself (ADR 0006,
addendum of 2026-10-04). A new program is added to its group in that script; a package
whose program is not there fails at `package()`, with nothing to install.
squint, skuff, validity-fprintd and cliamp build in their own trees, as upstream wrote them.
The ISO jobs build no packages at all: they index and sign the ones the
package jobs made. What is left of an image's time is mostly squashing the
kernel's firmware.

## Boot menus

Both boot menus on the ISO are branded, and neither can be exercised on a
development machine — only in CI or under QEMU.

`profiles/mkimg.alpymist.sh` replaces `mkimg.base.sh`'s `syslinux_gen_config`
and `grub_gen_config`. It does that from inside `profile_alpymist`, not at the
top of the file: `mkimage.sh` sources every `mkimg.*.sh` in turn and "alpymist"
sorts before "base", so a top-level definition is overwritten a moment later.

- **BIOS** is `vesamenu.c32` with a 640x480 background, which is the VESA mode
  every machine this targets has. `build_syslinux` is replaced too, because
  Alpine's only unpacks the text-mode modules.
- **UEFI** is GRUB with `gfxterm` and the same picture stretched from a
  1280x800 source. It is wrapped in `if loadfont ...; then`, exactly as the
  distributions' own `grub.cfg`s are: a `gfxterm` with no font is a black
  screen, and falling back to the plain console menu is the difference between
  plain and unusable. `grub_mod` gains `jpeg font gfxterm`, and the font comes
  out of Alpine's `grub` package.

  **What is embedded is all there is.** mkimage puts no GRUB module tree on
  the image, so a command that was not built into `bootaa64.efi` cannot be
  loaded at boot — it is not a command at all, and `grub.cfg` carries on past
  it silently, because it is not `set -e`. The menu then comes up branded in
  every way except the picture, which is a confusing thing to debug. Two
  separate faults of exactly that shape were found by booting, one ISO each:

  - `png.mod` does not exist for arm64-efi — 145 modules, `jpeg` among them
    and no PNG decoder. Hence the JPEG background; `jpeg.mod` is on both
    arm64-efi and x86_64-efi.
  - `background_image` is not in `gfxterm.mod`. It lives in
    `gfxterm_background.mod`, with `bitmap_scale` for `-m stretch`.

  Neither needs an ISO to check. Run `grub-mkimage --directory=/usr/lib/grub/
  <format>` with the module list and `strings` the result for the command you
  expect — a second, against twenty-five minutes.

The pictures themselves are drawn by `alpymist-wallpaper --boot` during the
`alpymist-splash` build and carried by its `alpymist-splash-boot` subpackage,
which nothing installs — the image build takes them out of it with `apk fetch`.
That is so the menu, the splash it hands over to and the desktop behind it are
all the same picture from the same code, rather than a PNG in the repository
that could drift.

## Channels

Installed systems upgrade with `apk upgrade`; an ISO is only for installing
(ADR 0006). They follow one of two channels:

- **stable**, `https://pkgs.alpymist.org/v3.25/alpymist`: Release runs,
  signed by hand. What the installer sets up.
- **dev**, `https://dev.pkgs.alpymist.org/v3.25/alpymist`: every push to
  main, signed by CI with the dev key.

Each address is for one Alpine release. A publish replaces the packages of the
release its run was built on and carries the others over, so systems still on
the one before keep being served, and Respin goes on rebuilding the last
release made for it until Alpine stops maintaining it (ADR 0031).

```sh
alpymist channel                  # which one this system follows
doas alpymist channel dev         # follow dev, trust its key, upgrade
doas alpymist channel stable      # back, distrust it, downgrade to stable
```

Dev packages are versioned `<pkgver>_git<UTC time of their last commit>`, which
apk sorts after the pkgver and before the next one, so dev stays ahead of the
release it follows and meets the next one when it arrives.

Dev packages are built exactly as stable's are, the release profile with its
full link-time optimisation, so a dev package is the program the release that
follows it ships. Dev differs only in keeping other people's compiled crates
from one run to the next.

### Setting up the dev channel (once)

1. Create `bisand/alpymist-packages-dev`, public, empty. In Settings → Pages,
   serve `main` from the root, with the custom domain `dev.pkgs.alpymist.org`
   and HTTPS enforced. Add a DNS `CNAME` from `dev.pkgs.alpymist.org` to
   `bisand.github.io`.
2. Make an SSH key, add its public half to that repository as a deploy key
   with write access, and nowhere else.
3. In `bisand/alpymist`, Settings → Environments, create `dev-channel`, limit
   its deployment branches to `main`, and give it two secrets:
   `DEV_CHANNEL_SIGNING_KEY` (`~/.config/alpymist/keys/alpymist-dev-2026.rsa`)
   and `DEV_CHANNEL_DEPLOY_KEY` (the SSH private key).
4. Publish stable once with `alpymist-keys` 2026-r1 and `alpymist`, so stable
   systems have the dev key and the command to switch.

Keep an offline copy of the dev signing key as well, and never put it in
`/etc/apk/keys` on a machine that should follow only stable.

### The guest repository

A third address, `https://guest.pkgs.alpymist.org/v3.24/guest`, is not a
channel and is not built here. It is for systems still on Alpine 3.24 and ends
with them: 3.25's own Mesa has the driver. It carries Alpine's Mesa with the virgl driver,
for Alpymist in a virtual machine (ADR 0018), and
[`bisand/alpymist-mesa`](https://github.com/bisand/alpymist-mesa) builds,
signs and publishes it each night that 3.24's mesa has moved. A system
follows it beside its channel, when the installer's switch was left on or
after `doas alpymist guest on`, until `alpymist base upgrade` takes it out.

What this repository holds of it is the public key, in `alpymist-keys`
beside dev's and trusted the same way, only on request. The private key is at
`~/.config/alpymist/keys/alpymist-guest-2026.rsa` and in that repository's
`guest-channel` environment as `GUEST_CHANNEL_SIGNING_KEY`. The address is a
`CNAME` from `guest.pkgs.alpymist.org` to `bisand.github.io`, and that
repository's `DOMAIN` variable, which its publish job writes to the site.

## Setting up the stable channel's publishing

Done once, on 2026-09-16. The same shape as dev, with the release key:

1. An SSH key whose public half is a deploy key on `bisand/alpymist-packages`
   with **write** access — a read-only one clones and then fails at the push,
   after the index is already signed.
2. A `stable-channel` environment in `bisand/alpymist` with
   `STABLE_CHANNEL_SIGNING_KEY` (`alpymist-2026.rsa`) and
   `STABLE_CHANNEL_DEPLOY_KEY` (the SSH private key).

Upload the signing key by redirection, not `--body "$(cat …)"`: command
substitution strips the trailing newline and `abuild-sign` needs the one after
`-----END … KEY-----`. It fails at signing time, not at upload.

```sh
gh api -X PUT repos/bisand/alpymist/environments/stable-channel
gh secret set STABLE_CHANNEL_SIGNING_KEY --env stable-channel \
  --repo bisand/alpymist < ~/.config/alpymist/keys/alpymist-2026.rsa
```

## Publishing stable

The repository at `https://pkgs.alpymist.org/v3.25/alpymist` is a GitHub
Pages site (`bisand/alpymist-packages`). Installed systems have it in
`/etc/apk/repositories` and trust it through `alpymist-keys`.

Only the index is signed, with the release key. Since 2026-09-16 that key is
a secret of the `stable-channel` environment and CI signs with it, on every
successful Release run of a published release; ADR 0002's addendum of that date
records what the change costs. apk takes a package whose hash is in a trusted
index and refuses one whose hash is not, whatever key abuild signed the package
with in CI. Dev is published by the same command with
`--channel dev --packages <dir> --commit <sha>`, which stable refuses: stable
takes a Release run by `--run`, so what is signed is a run that finished.

```sh
gh run list -w Release                    # pick a green run of main
cargo xtask publish --run <id>            # download, sign, verify; no push
cargo xtask publish --run <id> --push     # replace the site
```

The key is read from `~/.config/alpymist/keys/alpymist-2026.rsa` (`--key` to
override). Keep a copy offline; losing it means rotating the key through an
`alpymist-keys` update signed by the old one.

Installed systems only upgrade to a higher version, and the build number gives
every run one (Versions, below), so a change is always shipped. CI rebuilds
everything, and the builds are not reproducible yet, so `publish` keeps the
published file for any version already out and lists the packages that are new
— which, since the build number moves every run, is now all of them. Each
publish is a single force-pushed commit, keeping the site under Pages' size
limit; to roll back, publish an older run.

## The standalone Solitaire

`ci/build-standalone.sh OUT [TARGET...]` builds `alpymist-solitaire-console`
as one static file for each target, for a system that is not Alpymist
(ADR 0030). Release runs it for x86_64, aarch64 and armv7 and attaches the
files; CI builds the x86_64 one and runs its `--bench`, which paints a table
in memory. It needs rustup and nothing else: each target's own linker and C
runtime link it.

```sh
sh ci/build-standalone.sh out/standalone aarch64-unknown-linux-musl
```

## Versions

Every first-party package is `<the workspace version>-r<the run number of the
build>`: 0.0.4 built by Release run 8 is `0.0.4-r8` (ADR 0008). The version is
written down once, in `Cargo.toml`'s `[workspace.package]`, and repeated as
`pkgver` in each `aports/*/APKBUILD`, which `cargo xtask version` keeps in
step. The `pkgrel` in those files is never edited: `ci/build-packages.sh` sets
it from `BUILD`, which the workflows pass as `github.run_number`, and a local
`make iso` leaves it at 0.

```sh
cargo xtask version                       # CI's check: they all have to agree
cargo xtask version 0.0.5                 # write it everywhere, pkgrel back to 0
cargo update --workspace                  # and into Cargo.lock
```

squint, skuff, validity-fprintd, cliamp and `alpymist-keys` keep versions of their
own: they are built from pinned upstream releases and from a key file, not
from this workspace. Moving to a new squint, skuff, validity-fprintd or cliamp is
its `pkgver` and `sha512sums` in its `APKBUILD`.

### Cutting a release

1. `cargo xtask version <next>` and `cargo update --workspace`.
2. Commit and merge to main. CI's version check passes when they agree.
3. Publish a GitHub release tagged `v<next>`. Release refuses to build if the
   tag and the workspace disagree, then builds the packages and the ISOs and
   attaches the images.
4. Nothing. Publish to stable follows a successful Release run on its own
   (`publish-stable.yml`), signing the index with the release key from the
   `stable-channel` environment. To publish by hand instead — the key off CI,
   as ADR 0002 first had it — `cargo xtask publish --run <id> --push` still
   does exactly that.

Still planned:

1. `cargo deny check` and `cargo audit`.
2. An install test: install onto a scratch disk and boot the result.
3. Double-build reproducibility diff as a release gate.

## Dependencies

Every crate comes from crates.io, and every third-party one a manifest names
is on the list in `xtask/src/deps.rs` with what it is for (ADR 0023). CI runs
the check; a new dependency is a line added there, in the change that brings
it.

```sh
cargo xtask deps                          # CI's check
```

## Known limitation: `xtask smoke` on a macOS dev box

The smoke test spawns QEMU as a child process. In at least one sandboxed macOS
development environment that spawn hangs before QEMU produces any output — a
five-line `rustc`-built program reproduces it on `qemu-system-aarch64
--version`, so it is not xtask's logic. Running QEMU directly from a shell on
the same machine works every time.

If `make smoke` hangs locally, boot the image by hand instead:

```sh
qemu-system-aarch64 -M virt -cpu cortex-a72 \
  -bios /opt/homebrew/share/qemu/edk2-aarch64-code.fd \
  -device virtio-gpu-pci -m 2048 -smp 2 -display none -no-reboot -boot d \
  -serial file:/tmp/boot.log -cdrom out/alpymist-*-aarch64.iso
```

then read the probe report out of `/tmp/boot.log`. The Linux CI runners drive
`xtask smoke` normally.
