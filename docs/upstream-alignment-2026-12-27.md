# Upstream alignment — 2026-12-27

The tested protocol baseline is [jj 0.48.0](https://github.com/jj-vcs/jj/releases/tag/v0.48.0),
commit `7c41378fabc3603d72c4b77fc3ab77cc0aab1412`. The
[upstream Rust minimum](https://github.com/jj-vcs/jj/blob/v0.48.0/Cargo.toml)
remains 1.97.1. Doctor, local verification, blocking CI and release builds
use the same jj baseline.

## File and directory conflicts

The [0.48 changelog](https://github.com/jj-vcs/jj/blob/v0.48.0/CHANGELOG.md)
describes two fixes that affect which paths reach an editor.

- When [directory terms cancel](https://github.com/jj-vcs/jj/blob/v0.48.0/lib/tests/test_conflicts.rs#L802),
  jj can write conflict markers at the original file path.
- When [file terms cancel](https://github.com/jj-vcs/jj/blob/v0.48.0/lib/tests/test_merge_trees.rs#L304),
  jj can descend into the directory and report its conflicted files.

The [external tool check](https://github.com/jj-vcs/jj/blob/v0.48.0/cli/src/merge_tools/mod.rs#L492)
applies to the resulting file. A merge with three parents can therefore use
`--tool jjc` on a two-sided file. A remaining file/directory conflict still
fails before the tool runs.

The smoke test `jj_resolve_handles_canceled_directory_and_file_terms`
constructs both histories. A separate three-sided conflict keeps the
parent trees distinct. The test checks marker materialization, selects the
right side through jjc, and verifies that the other conflict remains listed
with its original bytes. The existing file/directory rejection test covers
the case where neither kind of entry cancels.

## Local acceptance before the toolchain update

On macOS arm64 with Rust 1.97.1 and jj 0.48.0, `./scripts/verify.sh full`
passed formatting, check, Clippy and 219 tests (126 unit, 8 tree-entry,
6 marker, 4 release-tag, 39 smoke and 36 PTY). All 89 integration tests
passed again with the exact jj version and prerequisites required.
The locked offline install succeeded and the installed doctor reported
`ok jj: jj 0.48.0 (tested protocol)`.

The local log is `target/jj-0.48.0-full.log`. Terminal transcripts are in
`target/protocol-evidence/`. Both workflow files parsed as YAML. Hosted CI,
Linux and Windows were not run locally.

## Toolchain and dependency update

The development, CI and release toolchain moved to
[Rust 1.101.0](https://doc.rust-lang.org/releases.html#version-11010-2026-12-24).
The locked graph passed `cargo +1.97.1 check --locked --all-targets --all-features`.
Linux CI repeats this check using the minimum from `Cargo.toml`.

The lockfile updates clap, serde, similar, toml, tree-sitter and
unicode-segmentation within their existing requirements. The graph still
uses crates.io exclusively and needs no new license exceptions. Local
cargo-deny 0.22.3 passed advisories, bans, licenses and sources. It warned
about parallel versions of syn, windows-link and windows-sys. See
`target/deny.log` for the dependency paths.

Actionlint 1.7.12 passed both workflows after the Action SHA updates.
ShellCheck and Pyflakes were unavailable.

On macOS arm64, `./scripts/verify.sh full` passed again with Rust 1.101.0
and jj 0.48.0, including all 219 tests, the 89 strict integration reruns,
offline installation and installed doctor. The updated log is
`target/rust-1.101.0-full.log`. Hosted CI and release builds remain unverified.
