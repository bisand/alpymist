# ADR 0023 — What Alpymist's programs depend on

**Status:** accepted · **Date:** 2026-10-04

## Context

At 0.3.4 `Cargo.lock` held 317 packages that are not ours, and the programs
the packages ship linked 164 of them. All came from crates.io and none was
chosen carelessly, but nothing said how one gets in: a dependency arrived as
a line in a `Cargo.toml`, in a change about something else, and was reviewed
as that something else.

Each is code that runs as the account, and in the lock screen, the password
dialog and the installer, code that a password passes through. Each is also
somebody else's release schedule, and a second copy of whatever it shares
with its neighbours.

## Decision

**As little as possible that is not ours.** What a few dozen lines of our own
would do is not a reason for a crate. DeniseUI is ours, as is anything else
published from `bisand/*`; those are allowed, and named one by one, since
anybody may publish under a prefix.

**What must be third-party comes from crates.io, and is well known.** No git
dependency, no other registry, no path outside the workspace. Well known
means widely used and maintained by people with a record: a judgement, made
once, at the moment the crate is added.

**That moment is an edit to a list.** `ALLOWED` in `xtask/src/deps.rs` names
every third-party crate a manifest in the workspace may name, with what it is
for. `cargo xtask deps`, which CI runs, fails when:

- a locked package comes from anywhere but crates.io, or from a path that is
  not a workspace member;
- a manifest names a third-party crate that is not on the list;
- the list names a crate nothing uses any more, so that it shrinks as the
  workspace does;
- `Cargo.lock` holds more third-party packages than `LOCKED`, the figure
  recorded beside the list.

The check reads `Cargo.lock` and the manifests a line at a time. A TOML
parser there would be a dependency of the check on dependencies.

## Consequences

- The list is of what the workspace names, not of everything that follows:
  a listed crate may bring others with it at its next release. `LOCKED` is
  what notices that, crudely. It counts the whole lockfile, of which the
  desktop preview's winit is some two thirds and ships nowhere; what a
  package actually links is not counted, because that takes every aport's
  build line and a target to work out.
- `cargo update` can raise the count with no manifest touched. Then the
  figure is raised, in that change, by someone who has looked at what came.
- Crates already there that the rule would not admit today stay on the list
  with the issue that removes them beside them: `nonstick` above all, a
  young crate under the lock screen (#111). The list is honest about what
  is, not only about what should be.
- Nothing here looks for advisories against the crates that are allowed.
  `cargo audit` does that and is not run; it is a tool to install and trust
  in CI, and a decision of its own.
- squint and validity-fprintd are built from their own repositories with
  their own lockfiles, and this check does not see them.

## Addendum, 2026-10-04: declared once

The check gained a fifth failure: a member that names a third-party crate
with a version of its own. Every such crate is now declared once, in
`[workspace.dependencies]`, and named by `workspace = true` where it is used,
with whatever features that member adds. `png = "0.17"` had been written in
seventeen manifests and `toml` in eleven, with three lists of features; that
is how a workspace comes to lock two versions of a thing without anybody
choosing to.

## Addendum, 2026-12-12: what ships is counted, not what is locked

`LOCKED` capped the whole lockfile, and above said why it could do no better:
what a package links "takes every aport's build line and a target to work
out". Since ADR 0006's addendum of 2026-10-04 there is one build line, in
two groups, in `ci/build-programs.sh`, and the check reads it there. For
each group, with its features, and for `aarch64-unknown-linux-musl` and
`x86_64-unknown-linux-musl`, `cargo tree` lists what is compiled, build
scripts and proc-macros included; every version of every third-party crate
in any of those is counted, and `SHIPPED` caps it. It replaces `LOCKED`.

What prompted it: the lockfile had grown from 266 to 268 because
anstyle-query, anstyle-wincon and polling moved to windows-sys 0.101 while
the rest stayed on 0.61. Two crates only Windows compiles failed the weekly
`cargo update` for a week, and held back serde_json 1.0.157 and its fixes
for three advisories. Of the 268, the packages compile 94; the rest are the
desktop preview's winit and what it brings, and other platforms' crates,
none of them on a machine. A figure that moves with those asks a person
about the wrong crates and says nothing about the ones that matter.

What was given up: a crate only the preview, a test or another platform
needs no longer has to be argued for by count. It is still compiled on a
developer's machine and in CI's lint job, and its build script runs there.
`ALLOWED` still names every crate a manifest names, and the lockfile's size
is still printed. ADR 0031's "`LOCKED` growing fails it" now means
`SHIPPED`.
