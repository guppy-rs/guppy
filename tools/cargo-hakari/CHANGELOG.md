# Changelog

All notable changes to this project will be documented in this file.

<!-- next-header -->
## Unreleased - ReleaseDate

This release has a few bugfixes to hakari output. If you check for `cargo hakari
generate --diff` in CI, it may fail until you regenerate the workspace-hack.

### Added

- `platforms` in `hakari.toml` now supports custom `--cfg` flags and target
  features ([#850](https://github.com/guppy-rs/guppy/issues/850)). To
  set these options, define a platform as a table rather than as a triple string.
  For example, to unify features for builds both with and without
  `--cfg tracing_unstable`:

  ```toml
  platforms = [
      "x86_64-unknown-linux-gnu",
      { triple = "x86_64-unknown-linux-gnu", flags = ["tracing_unstable"] },
  ]
  ```

  Along with `triple`, a platform's table can have:

  - `flags`, which are written without the `--cfg`. Flags that have a value are
    also supported, such as `flags = ['getrandom_backend="custom"']`.
  - `target-features`, a list of the target features that are on in your builds.
    The list must be complete, including the ones that Rust turns on by default.
  - `debug-assertions = false`, if your `RUSTFLAGS` turn off debug assertions.

  `cargo hakari` assumes that these options apply to everything in your build.
  If you pass in `--target` to Cargo, they don't apply to proc macros, build
  scripts, and their dependencies, so you'll need a second entry for the same
  triple. For what to put in it, see the documentation for `platforms`.

  `cargo hakari explain` and `cargo hakari verify` now show the flags and target
  features of each platform, and whether its debug assertions are off.

### Changed

- Builtin targets updated to Rust 1.99.
- Error reporting is now significantly better through the use of stronger types throughout hakari (and cargo-hakari).

### Fixed

- `cargo hakari` commands other than `init` now exit with an error, rather than
  panicking, if `hakari-package` isn't set in `hakari.toml`. The error explains
  how to set it.

- When the `CARGO` environment variable isn't set (for example, when
  `cargo-hakari` is run directly rather than as `cargo hakari`), `cargo-hakari`
  now looks up `cargo` on `PATH`. Previously, it looked for `cargo` in the
  current directory.

- `cargo-hakari` no longer panics if the `CARGO` environment variable isn't
  valid UTF-8. In that case, it also now reads the package graph with the
  `cargo` that `CARGO` points to, rather than with `cargo` from `PATH`.

- Errors from parsing `hakari.toml` now point at the line and column of the
  problem.

- `cargo hakari generate` could leave out a feature that was needed, if another
  feature turned it on only on some platforms.

  For example, say that you have two crates, `server` and `cli`:

  ```toml
  # server/Cargo.toml
  [dependencies]
  tracing-core = { version = "=0.1.32", features = ["valuable"] }

  # cli/Cargo.toml
  [dependencies]
  tracing-core = "=0.1.32"
  ```

  Previously, `cargo hakari generate` left out `valuable`:

  ```toml
  # workspace-hack/Cargo.toml
  [dependencies]
  tracing-core = { version = "0.1" }
  ```

  That's because `tracing-core`'s `default` feature also turns on `valuable`,
  but only if you build with `--cfg tracing_unstable`. Without that flag, Cargo
  built `tracing-core` twice, and `cargo hakari verify` failed.

  `cargo hakari generate` now lists `valuable`:

  ```toml
  # workspace-hack/Cargo.toml
  [dependencies]
  tracing-core = { version = "0.1", features = ["valuable"] }
  ```

  This applies to `dep-format-version` 3 and above.

- `cargo hakari generate` could miss a dependency that the workspace-hack itself
  caused to be built in a different way on one of your `platforms`.

  For example, say that `platforms` includes `x86_64-unknown-linux-gnu`, and
  that you have two crates, `server` and `cli`:

  ```toml
  # server/Cargo.toml
  [dependencies]
  mio = { version = "1", features = ["net"] }

  [target.'cfg(target_os = "linux")'.dependencies]
  log = { version = "0.4", features = ["std"] }

  # cli/Cargo.toml
  [dependencies]
  mio = "1"

  [target.'cfg(target_os = "linux")'.dependencies]
  mio = { version = "1", features = ["net"] }
  log = { version = "0.4", features = ["std"] }
  ```

  Previously, `cargo hakari generate` only listed `mio`:

  ```toml
  # workspace-hack/Cargo.toml
  [dependencies]
  mio = { version = "1", features = ["net"] }
  ```

  But `mio` depends on `log` without its `std` feature. So on Linux, the
  workspace-hack itself built `log` without `std`, while `server` and `cli`
  built it with `std`, and `cargo hakari verify` failed.

  `cargo hakari generate` now also lists `log` for Linux:

  ```toml
  # workspace-hack/Cargo.toml
  [dependencies]
  mio = { version = "1", features = ["net"] }

  [target.x86_64-unknown-linux-gnu.dependencies]
  log = { version = "0.4", default-features = false, features = ["std"] }
  ```

- `cargo hakari verify` could fail without saying which dependency was the
  problem. This happened if a dependency was built with one set of features for
  the target, and a different one for the host (that is, for build scripts and
  proc macros). `verify` now shows that dependency, and how it was built. It
  also no longer reports packages that are in `final-excludes`.

- If `output-single-feature = true` was set in `hakari.toml`, `cargo hakari
  verify` always failed. It now ignores this option.

- With `unify-target-host = "none"` and `resolver = "2"` or `"3"`, a dependency
  is allowed to have different features for the target and the host. Previously,
  `cargo hakari verify` failed anyway, and `cargo hakari generate` added lines
  that weren't needed.

- `cargo hakari generate` now adds fewer lines that aren't needed.

  For example, say that you have two crates, `server` and `cli`:

  ```toml
  # server/Cargo.toml
  [dependencies]
  thiserror = "=2.0.12"
  tokio = { version = "=1.45.0", features = ["macros"] }

  # cli/Cargo.toml
  [dependencies]
  thiserror = { version = "=2.0.12", default-features = false }
  ```

  Here, `cli` turns off `thiserror`'s default features, and only `server` builds
  `tokio-macros`, a proc macro which needs `syn` with `full`. So
  `cargo hakari generate` lists `thiserror` and `syn`. Previously, it also
  listed `proc-macro2` and `quote`:

  ```toml
  # workspace-hack/Cargo.toml
  [dependencies]
  thiserror = { version = "2" }

  [build-dependencies]
  proc-macro2 = { version = "1" }
  quote = { version = "1" }
  syn = { version = "2", features = ["full"] }
  ```

  Your crates always build `proc-macro2` and `quote` with their `default`
  feature, but the `syn` line by itself builds them without it. `cargo hakari`
  used to check that line without looking at the `thiserror` line, so it listed
  both of them. Cargo always builds the two lines together, and the `thiserror`
  line turns that feature on, so `cargo hakari generate` now leaves out
  `proc-macro2` and `quote`:

  ```toml
  # workspace-hack/Cargo.toml
  [dependencies]
  thiserror = { version = "2" }

  [build-dependencies]
  syn = { version = "2", features = ["full"] }
  ```

  This also fixes a case where, with `final-excludes`, `cargo hakari verify`
  failed right after `cargo hakari generate`.

  If you set `platforms`, some lines may also move from the top-level sections
  to the `[target.<triple>]` sections. This is rare with `resolver = "2"` and
  `"3"`, and more common with `resolver = "1"`.

## [0.9.39] - 2026-09-19

### Added

- `cargo hakari explain` now produces more helpful explanations in several cases.

### Changed

- Builtin targets updated to Rust 1.98.

- `.config/hakari.toml` is now parsed strictly according to the TOML 1.1
  specification; configuration that the lenient `toml` 0.5 parser accepted but
  that is not valid TOML is now rejected.

- MSRV updated to Rust 1.91, as required by dependencies.

### Fixed

- `cargo hakari generate` no longer accidentally creates cycles:

  - `cargo hakari generate` no longer adds third-party packages that depend on
    the workspace-hack package, or on a workspace member that hakari manages,
    directly or transitively through normal or build dependencies. (Dev-only
    dependencies are ignored, since Cargo permits cycles through them.) This
    happens when a workspace member is also published and a `[patch]` section
    redirects the published version's workspace-hack dependency back into the
    workspace. In that case hakari would end up introducing a cycle ([#499]).

  - `cargo hakari generate` no longer adds workspace packages to the
    workspace-hack. Previously, a workspace member depended on by a third-party
    package could be added to the workspace-hack, which would form a cycle.

- `cargo hakari manage-deps` now behaves correctly in more situations:

  - `cargo hakari manage-deps` adds a normal `workspace-hack` dependency to
    workspace members whose existing dependency on it is dev-only or build-only.
    Previously, such members were treated as already managed, even though their
    normal builds weren't unified.

    A `[dev-dependencies]` line is removed at the same time, since it is 
    redundant once the normal dependency exists.

  - `cargo hakari manage-deps` now removes the `workspace-hack` dependency from
    the `[dev-dependencies]`, `[build-dependencies]` and platform-specific
    `[target.*]` sections of excluded crates. Previously only `[dependencies]`
    was edited, so a crate with one of these other kinds of dependencies
    on the workspace-hack was reported as needing a change on every run.

  - `cargo hakari manage-deps` no longer adds an unconditional `workspace-hack`
    dependency to a crate whose only `[dependencies]` line for it is
    platform-specific or optional and has no version requirement. Previously,
    with `dep-format-version` 2 or later and a `workspace-hack-line-style` other
    than `workspace-dotted`, such a line was treated as needing an update, and
    the update was written as a new unconditional line rather than in place.

- Updated guppy to 0.19.0, which fixes a number of bugs around Cargo simulation.
  In our testing across several real-world workspaces, we did not find any
  where the workspace-hack contents changed. If they changed for you, please
  update your workspace-hack `Cargo.toml`.

[#499]: https://github.com/guppy-rs/guppy/issues/499

## [0.9.38] - 2026-05-21

### Fixed

- Updated guppy to 0.17.26, picking up a number of self-loop fixes.

### Changed

- Builtin targets updated to Rust 1.94.

## [0.9.37] - 2025-12-26

### Changed

- Builtin targets updated to Rust 1.92.
- MSRV updated to Rust 1.86.

## [0.9.36] - 2025-02-20

### Changed

- Builtin targets updated to Rust 1.85.

## [0.9.35] - 2025-01-05

### Added

Added support for custom sparse registries (`sparse+https://...`). Thanks to [jonhoo](https://github.com/jonhoo) for your first contribution!

## [0.9.34] - 2024-12-22

### Added

Added support for the upcoming [Cargo resolver version
3](https://doc.rust-lang.org/beta/cargo/reference/resolver.html#resolver-versions):
`resolver = "3"` in `.config/hakari.toml`. Resolver version 3 enables MSRV-aware
version resolution in Cargo.

The portion of dependency resolution that hakari works with (package and feature
resolution) happens after dependency versions have been resolved and
`Cargo.lock` is refreshed. This means that from hakari's perspective, resolver
version 3 is the same as version 2. You are welcome to keep using `resolver = "2"` if you like.

### Changed

- MSRV for compiling hakari updated to Rust 1.82.
- Builtin targets updated to Rust 1.83.

## [0.9.33] - 2024-10-06

### Fixed

`cargo hakari init` now sets `edition = "2021"` in the created workspace-hack's `Cargo.toml`. This
silences a Cargo warning about a missing edition.

## [0.9.32] - 2024-10-02

### Fixed

- Fixed a case of dependency matching with renamed packages ([#317]).

[#317]: https://github.com/guppy-rs/guppy/pull/317

## [0.9.31] - 2024-09-11

### Changed

- Builtin targets updated to Rust 1.81.

## [0.9.30] - 2024-07-29

### Fixed

- Fixed a crash in some workspaces ([#292]).
- The `workspace-dotted` line style no longer requires that the root `Cargo.toml`'s `workspace.dependencies.workspace-hack` have a version set.

### Changed

- MSRV updated to Rust 1.75.
- Builtin targets updated to Rust 1.80.

[#292]: https://github.com/guppy-rs/guppy/pull/292

## [0.9.29] - 2024-02-04

### Added

- The default `hakari.toml` template for new projects now suggests Apple Silicon
  (`aarch64-apple-darwin`) as well.
- New documentation about using the workspace-hack with a `[patch]` directive.

### Changed

- Builtin platforms updated to Rust 1.75.

### Fixed

- Consider dev-dependencies of proc-macro crates -- previously, we weren't doing so.

This may change some checked-in workspace-hacks, but it is a bugfix and not a breaking change.
Testing against several real-world workspace-hacks, only one of them changed.

## [0.9.28] - 2023-10-03

### Added

New config option `workspace-hack-line-style`, with three possible values:

- _"full"_: `my-workspace-hack = { version = "0.1", path = ... }`. This is the default and a
  good way to get started.

- _"version-only"_: `my-workspace-hack = { version = "0.1" }`. Specifying versions this way is
  useful if you've published a stub crate to crates.io (see the [publishing](crate::publishing)
  section). You can use this in combination with a `patch` directive in the root `Cargo.toml`:

  ```toml
  [patch.crates-io.my-workspace-hack]
  path = "workspace-hack"
  ```

- _"workspace-dotted"_: `my-workspace-hack.workspace = true`. To use this, define a workspace
  dependency in the root `Cargo.toml`:

  ```toml
  [workspace.dependencies]
  my-workspace-hack = { version = "0.1", path = "workspace-hack" }

  # or, along with a patch directive:
  my-workspace-hack = { version = "0.1" }
  ```

### Changed

- MSRV updated to Rust 1.70.
- Builtin platforms updated to Rust 1.73.

## [0.9.27] - 2023-07-29

### Changed

- Builtin platforms updated to Rust 1.71.

## [0.9.26] - 2023-06-25

### Changed

- Internal dependency updates: updated guppy to 0.17.0.

## [0.9.25] - 2023-06-19

### Fixed

- `target_os = "none"` is now correctly evaluated.

### Changed

- MSRV updated to Rust 1.66.
- Builtin platforms updated to Rust 1.70.

## [0.9.24] - 2023-04-15

### Fixed

Canonicalize paths correctly on Windows ([#70]).

## [0.9.23] - 2023-01-18

### Added

Introduced a new `dep-format-version`, version 4, with a change to always sort outputs alphabetically. This
matches the order produced by [cargo-sort](https://crates.io/crates/cargo-sort) ([#65]).

[#65]: https://github.com/guppy-rs/guppy/issues/65

## [0.9.22] - 2023-01-18

(Publishing this release was cancelled due to a bug in it.)

## [0.9.21] - 2023-01-14

### Fixed

Update README.md with fixed install instructions.

## [0.9.20] - 2023-01-14

### Fixed

Fixed install instructions.

## [0.9.19] - 2023-01-14

### Added

Release binaries are now available on GitHub Releases for quicker installation locally and in CI.

You can install release binaries:

- using `cargo binstall` with `cargo binstall cargo-hakari`
- in GitHub Actions CI, using:

  ```yml
  - name: Install cargo-hakari
    uses: taiki-e/install-action@v2
    with:
      tool: cargo-hakari
  ```

## [0.9.18] - 2023-01-08

### Added

Introduced a new `dep-format-version`, version 3, with these changes:

- Always elide build metadata from version strings (e.g. with the semver string `5.4.0+g7f361a3`, don't show the bit after the + sign). Thanks [Nikhil Benesch](https://github.com/guppy-rs/guppy/pull/57) for your first contribution!
- Remove private features from the workspace-hack's Cargo.toml. This should simplify the output greatly.

### Changed

- MSRV updated to Rust 1.62.
- Builtin target platforms updated to Rust 1.66.

## [0.9.17] - 2022-12-04

### Fixed

- Fixed a panic in rare circumstances ([#38]).

[#38]: https://github.com/guppy-rs/guppy/issues/38

## [0.9.16] - 2022-11-07

### Added

- cargo-hakari now works with `cfg()` specifications that contain `target_abi` in them.

## [0.9.15] - 2022-09-30

### Changed

- Repository location update.
- MSRV updated to Rust 1.58.

Thanks to [Carol Nichols](https://github.com/carols10cents) for her contributions to this release!

## [0.9.14] - 2022-05-29

### Changed

- Dependency updates: in particular, guppy updated to 0.14.2.

## [0.9.13] - 2022-03-14

### Changed

- Support for weak and namespaced features.
- Target platforms updated to Rust 1.59.
- MSRV updated to Rust 1.56.

## [0.9.12] - 2022-02-06

### Fixed

- A small fix to Cargo build simulations ([#596](https://github.com/facebookincubator/cargo-guppy/issues/596)). This is not a breaking change to the hakari output because it is a bugfix.

## [0.9.11] - 2021-12-08

- Reverted the changes in version 0.9.9 because of [#524](https://github.com/facebookincubator/cargo-guppy/issues/524).

## [0.9.10] - 2021-12-06

### Added

- A new `explain` command prints out information about why a dependency is in the workspace-hack.

### Changed

- The `verify` command now uses `explain` to print out information about failing crates.

## [0.9.9] - 2021-11-28

### Added

- Support for using the already-published [workspace-hack crate](https://crates.io/crates/workspace-hack)
  on crates.io, which makes publishing seamless for new users.

### Changed

- `cargo hakari init`: the default crate name is always `workspace-hack` now.
  - This makes publishing seamless for new users.

## [0.9.8] - 2021-11-27

### Added

- Support for [publishing a dummy workspace-hack](https://docs.rs/cargo-hakari/latest/cargo_hakari/publishing). This is an
  alternate publishing method that integrates better with existing workflows.
- New config option `dep-format-version`, to control `workspace-hack = ...` lines in other `Cargo.toml`s.
  - Newly initialized workspaces have `dep-format-version = "2"`.
  - Version 2 is required for the alternate publishing method.

### Changed

- The default config file location is now `.config/hakari.toml`. `.guppy/hakari.toml` continues to be supported
  as a fallback, so existing users are unaffected.

## [0.9.7] - 2021-11-25

(This release was yanked because it contained a few bugs.)

## [0.9.6] - 2021-10-09

### Fixed

- Backed out the [algorithmic improvement](https://github.com/facebookincubator/cargo-guppy/pull/468) from earlier
  because it didn't handle some edge cases.
- Also simulate builds with dev-dependencies disabled.
- Remove empty sections from the output.

## [0.9.5] - 2021-10-04

### Added

- Support for alternate registries through the `[registries]` section in the config.
  - This is a temporary workaround until [Cargo issue #9052](https://github.com/rust-lang/cargo/issues/9052) is resolved.
- Enable ANSI color output on Windows.

### Fixed

- [Fixed some workspace-hack contents missing in an edge case.](https://github.com/facebookincubator/cargo-guppy/pull/476)

### Optimized

- An [algorithmic improvement](https://github.com/facebookincubator/cargo-guppy/pull/468) in `hakari` makes computation up to 33% faster.

## [0.9.4] - 2021-10-04

### Fixed

- Fixed the configuration example in the readme.

## [0.9.3] - 2021-10-03

### Changed

- The new `"auto"` strategy for the `unify-target-host` option is now the default.
- Updated documentation.

### Fixed

- Fix a rustdoc issue.

## [0.9.2] - 2021-10-01

This was tagged, but never released due to
[docs.rs and rustc nightly issues](https://github.com/rust-lang/docs.rs/issues/1510).

## [0.9.1] - 2021-10-01

### Fixed

- Fix invocation as a cargo plugin.

## [0.9.0] - 2021-10-01

Initial release.

<!-- next-url -->
[0.9.39]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.39
[0.9.38]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.38
[0.9.37]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.37
[0.9.36]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.36
[0.9.35]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.35
[0.9.34]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.34
[0.9.33]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.33
[0.9.32]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.32
[0.9.31]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.31
[0.9.30]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.30
[0.9.29]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.29
[0.9.28]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.28
[0.9.27]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.27
[0.9.26]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.26
[0.9.25]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.25
[0.9.24]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.24
[0.9.23]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.23
[0.9.22]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.22
[0.9.21]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.21
[0.9.20]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.20
[0.9.19]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.19
[0.9.18]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.18
[0.9.17]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.17
[0.9.16]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.16
[0.9.15]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.15
[0.9.14]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.14
[0.9.13]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.13
[0.9.12]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.12
[0.9.11]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.11
[0.9.10]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.10
[0.9.9]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.9
[0.9.8]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.8
[0.9.7]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.7
[0.9.6]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.6
[0.9.5]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.5
[0.9.4]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.4
[0.9.3]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.3
[0.9.2]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.2
[0.9.1]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.1
[0.9.0]: https://github.com/guppy-rs/guppy/releases/tag/cargo-hakari-0.9.0
