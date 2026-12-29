# Changelog

<!-- next-header -->
## Unreleased - ReleaseDate

## [0.19.0] - 2026-12-29

Platforms can now have custom `--cfg` flags and target features, and this
release has several fixes to the generated workspace-hack and to verification.
There are breaking API changes, mostly because platforms are now `Platform`
instances rather than triple strings. The generated output may change, so you
may need to regenerate your workspace-hack.

### Changed

- Platforms are now `Platform` instances, which can have custom `--cfg` flags,
  target features, and debug assertions turned off
  ([#850](https://github.com/guppy-rs/guppy/issues/850)).

  - `HakariBuilder::set_platforms` takes `Platform` instances rather than triple
    strings, and returns a `PlatformError` rather than a `TargetSpecError`. It
    rejects a platform with an invalid flag or target feature, and one that's
    defined by target JSON or `rustc --print=cfg` output. To pass in a plain
    triple:

    ```rust
    // Before
    builder.set_platforms(["x86_64-unknown-linux-gnu"])?;

    // After
    builder.set_platforms([Platform::new(
        "x86_64-unknown-linux-gnu",
        TargetFeatures::Unknown,
    )?])?;
    ```

  - `HakariBuilder::platforms` returns `&Platform` instances. To get a triple,
    call `Platform::triple_str`.
  - `HakariBuilderSummary::platforms` is now a `Vec<PlatformSummary>` rather
    than a `Vec<String>`. In a serialized `HakariConfig` or
    `HakariBuilderSummary`, a platform can be a triple string as before, or a
    table with a `triple` and optional `flags`, `target-features`, and
    `debug-assertions`. Existing summaries still deserialize, and summaries with
    only plain triples are serialized as before. For more, see [the `cargo
    hakari` documentation](https://docs.rs/cargo-hakari/latest/cargo_hakari/config).
  - `HakariBuilder::from_summary` and `HakariBuilderSummary::to_hakari_builder`
    return a new `summaries::FromSummaryError` rather than `guppy::Error`. Its
    variants are `Guppy`, which has the `guppy::Error`, and `Platform`, which
    has a `PlatformError`.
  - The output of `HakariExplain::display` and `VerifyErrors::display` now shows
    each platform's flags and target features, and whether its debug assertions
    are off.
  - In `internals`, the platform indexes in `OutputKey` and `ComputedMap` are
    now the separate types `OutputPlatform` and `InputPlatform`, rather than
    `Option<usize>`. In both, `Always` replaces `None`.
    `OutputKey::platform_idx` is now `OutputKey::platform`.

    There's one input platform for each platform that you configure, but only
    one output platform for each distinct triple. To find the platform for an
    index, use the new `Hakari::input_platform` and `Hakari::output_triple`
    methods instead of `HakariBuilder::platforms().nth(idx)`.

- In `internals`, `ComputedMap` is now a flat `iddqd::IdOrdMap` of
  `DependencyBuild` values, one for each way that a dependency is built on each
  input platform. It is ordered by dependency first, rather than by platform.
  `ComputedValue`, `ComputedInnerMap` and `ComputedInnerValue` have been removed,
  and `fixed_up` is now a method.

  To get all the builds for a dependency on an input platform, use a range query.
  (For every input platform, use `|key| key.package_id.cmp(package_id)`.)

  ```rust
  // Before
  hakari.computed_map.get(&(input, package_id));

  // After
  hakari
      .computed_map
      .range_by(|key| (key.package_id, key.input).cmp(&(package_id, input)));
  ```

- In `internals`, `OutputMap` is now a flat `iddqd::IdOrdMap` of
  `OutputDependency` values, one for each line in the output. It is ordered by
  section, then dependency.

- `HakariBuilder::to_summary` and `HakariBuilderSummary::new` now return a
  `HakariBuilderSummary` rather than a `Result`, since they can't fail. For the
  same reason, `TomlOutError::Platform` has been removed.
- `cli_ops::ApplyError::message` has been removed. To find out what went wrong,
  call the new `ApplyError::kind` method, which returns an `ApplyErrorKind`.
- Workspace-hack crates that hakari creates now allow Cargo's
  `unused_dependencies` lint, which Rust 1.100 and above can report for them.
  Older versions of Cargo warn about an unused manifest key instead. Existing
  workspace-hacks aren't changed.
- Builtin targets updated to Rust 1.99.

### Fixed

- Hakari no longer leaves out dependencies and features that are needed:

  - With dep format version 3 and above, a feature is no longer left out if
    another feature turns it on only on some platforms. For example,
    `tracing-core` 0.1.32's `default` feature turns on `valuable`, but only with
    `--cfg tracing_unstable`. Previously, hakari left out `valuable` if
    `default` was listed, and the generated workspace-hack failed verification.
  - A line that hakari adds for every platform can cause another dependency to
    be built differently on one platform. For example, `mio` depends on `log`
    without its `std` feature, but on Linux, your own crates might always use
    `log` with `std`. If hakari lists `mio`, it now also lists `log` with `std`
    for Linux.
  - If platforms are set, dependencies under `cfg(true)` and
    `cfg(debug_assertions)` are now taken into account, matching Cargo.

  In rare cases, one of the new features or lines isn't strictly needed, which
  is harmless.

- Hakari now adds fewer lines that aren't needed:

  - It now checks all the sections that Cargo builds together, such as
    `[dependencies]` and `[build-dependencies]`, rather than one section at a
    time. With final excludes, this also fixes a case where the generated
    workspace-hack failed verification. If platforms are set, some lines may
    move from the top-level sections to the `[target.<triple>]` sections. This
    is rare with versions 2 and 3 of the resolver, and more common with version
    1.
  - With `UnifyTargetHost::None` and version 2 or 3 of the resolver, hakari no
    longer lists a dependency only because it's built with different features
    for the target and the host. Previously, verification also failed for such a
    dependency, even though this option allows it.

- Verification has two fixes:

  - `VerifyErrors::dependency_ids` now includes dependencies that are built with
    one set of features for the target and a different one for the host.
    Previously, verification failed without listing them. It also no longer
    includes final excludes.
  - `HakariBuilder::verify` now ignores `output_single_feature`. Previously, it
    always failed if this option was set to true.

- Errors from parsing a `HakariConfig` now point at the line and column of the
  problem.

- Several APIs now work when a workspace member or the workspace-hack is outside
  the workspace root, such as a member at `/repo/packages/app` in a workspace
  rooted at `/repo/rust`. (This is an uncommon but supported way to use Cargo
  workspaces.) Previously:

  - `cli_ops::WorkspaceOps::apply` panicked if it had to add or update the
    workspace-hack dependency of a member outside the workspace root, sometimes
    after it had already edited other `Cargo.toml` files. It returned an error
    if the workspace-hack was outside the workspace root.
  - `Hakari::write_toml` and `Hakari::to_toml_string` could panic if the
    workspace-hack was outside the workspace root, for example if they had to
    list a path dependency inside the workspace root.
  - `HakariBuilder::read_toml` and `Hakari::read_toml` could fail to open the
    workspace-hack's `Cargo.toml` if the workspace-hack was outside the
    workspace root and the workspace root was reached through a symlink.

- `WorkspaceOps::apply` now supports a workspace-hack directory that is a
  symlink, and writes the symlink's path to each member's `Cargo.toml`.
  Previously, it wrote the path of the directory that the symlink points to, so
  Cargo saw two packages with the same name and failed. If that directory was
  outside the workspace root, `apply` returned an error instead.

- With `HakariOutputOptions::set_absolute_paths`, path dependencies outside the
  workspace root are now written out without `..` in them. For example,
  `/repo/rust/../libs/dep` is now `/repo/libs/dep`.

## [0.18.0] - 2026-09-19

### Added

- `Hakari::structural_excludes` and `Hakari::is_structural_excluded` report
  the *structural excludes*: the packages that are never added to the
  workspace-hack, described under Fixed below.

### Changed

- `Hakari::toml_name_map` now returns an `iddqd::IdOrdMap` of `TomlNameEntry`
  values, keyed and ordered by the name each dependency is written out under.
- Updated `toml` to 1.1.4 and `toml_edit` to 0.25.13.
  - `HakariConfig::from_str`, `HakariBuilderSummary::to_string` and
    `HakariBuilderSummary::write_to_string` now return error types from `toml`
    1.x, and `TomlOutError::Toml` wraps `toml` 1.x's `ser::Error`, a breaking
    change for code that names those types.
  - Configuration files are parsed strictly according to the TOML 1.1
    specification; documents that the lenient `toml` 0.5 parser accepted but
    that are not valid TOML are now rejected.
- Updated the re-exported `diffy` to 0.5.2. hakari does not enable any of
  `diffy`'s optional features. To use `PatchFormatter::with_color`, add a
  direct dependency on `diffy` 0.5 with the `color` feature enabled.
- MSRV updated to Rust 1.91, as required by dependencies.

### Fixed

- Hakari no longer adds third-party packages that depend on the workspace-hack
  package, or on a workspace member that hakari manages, directly or
  transitively through normal or build dependencies. (Dev-only dependencies are
  ignored, since Cargo permits cycles through them.) This typically happens when a
  workspace member is also published and a `[patch]` section redirects the
  published version's workspace-hack dependency back into the workspace. In
  that case hakari would end up introducing a cycle ([#499]).
- The fixpoint step of the computation no longer adds workspace packages to
  `Hakari::computed_map` or `Hakari::output_map`. Previously, a third-party
  package that depended on a workspace member could cause that member to be
  added to the workspace-hack, which would form a cycle.
- Generated names for path and workspace dependencies no longer depend on
  `camino`'s `Hash` implementation, which changed in `camino` 1.2.3. The
  output now matches hakari built against `camino` 1.2.2 and earlier. Builds
  of hakari 0.17.9 against `camino` 1.2.3 or later produced different names;
  those revert to the original names with this release.
- Updated guppy to 0.19.0, which fixes a number of bugs around Cargo simulation.
  In our testing across several real-world workspaces, we did not find any
  where the workspace-hack contents changed. If they changed for you, please
  update your workspace-hack `Cargo.toml`.

[#499]: https://github.com/guppy-rs/guppy/issues/499

## [0.17.9] - 2025-12-26

### Changed

- Builtin targets updated to Rust 1.92.
- MSRV updated to Rust 1.86.

## [0.17.8] - 2025-02-20

### Changed

Updated target-spec to version 3.4.2.

## [0.17.7] - 2025-01-05

### Added

Added support for custom sparse registries (`sparse+https://...`). Thanks to [jonhoo](https://github.com/jonhoo) for your first contribution!

## [0.17.6] - 2024-12-22

### Added

Added support for the upcoming [Cargo resolver version
3](https://doc.rust-lang.org/beta/cargo/reference/resolver.html#resolver-versions).
Resolver version 3 enables MSRV-aware version resolution in Cargo.

The portion of dependency resolution that hakari works with (package and feature
resolution) happens after dependency versions have been resolved and
`Cargo.lock` is refreshed. This means that from hakari's perspective, resolver
version 3 is the same as version 2.

### Changed

- Builtin targets updated to Rust 1.83.
- MSRV updated to Rust 1.82.

## [0.17.5] - 2024-10-06

### Fixed

`cargo hakari init` now sets `edition = "2021"` in the created workspace-hack's `Cargo.toml`. This
silences a Cargo warning about a missing edition.

## [0.17.4] - 2024-09-11

### Changed

- Builtin targets updated to Rust 1.81.

## [0.17.3] - 2024-07-29

### Fixed

- Fixed a crash in some workspaces ([#292]).

### Changed

- Updated MSRV to Rust 1.75.
- Builtin targets updated to Rust 1.80.

[#292]: https://github.com/guppy-rs/guppy/pull/292

## [0.17.2] - 2024-02-04

### Added

- The default `hakari.toml` template for new projects now suggests Apple Silicon
  (`aarch64-apple-darwin`) as well.

### Fixed

- Consider dev-dependencies of proc-macro crates -- previously, we weren't doing so.

This may change some checked-in workspace-hacks, but it is a bugfix and not a breaking change.
Testing against several real-world workspace-hacks, only one of them changed.

## [0.17.1] - 2023-10-03

### Fixed

Add `WorkspaceHackLineStyle` to list of public exports.

## [0.17.0] - 2023-10-03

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

## [0.16.0] - 2023-07-29

### Changed

- `guppy` updated to 0.17.1.

## [0.15.0] - 2023-06-25

### Changed

- `guppy` updated to 0.17.0.

## [0.14.0] - 2023-06-19

### Changed

- `guppy` updated to 0.16.0.

## [0.13.2] - 2023-04-15

### Fixed

Canonicalize paths correctly on Windows ([#70]).

### Changed

MSRV updated to Rust 1.66.

[#70]: https://github.com/guppy-rs/guppy/pull/70

## [0.13.1] - 2023-01-14

### Fixed

The default template for `hakari.toml` now specifies `dep-format-version = "4"`.

## [0.13.0] - 2023-01-14

### Added

Introduced a new `dep-format-version`, version 4, with a change to always sort outputs alphabetically. This
matches the order produced by [cargo-sort](https://crates.io/crates/cargo-sort) ([#65]).

[#65]: https://github.com/guppy-rs/guppy/issues/65

## [0.12.0] - 2023-01-08

### Added

Introduced a new `dep-format-version`, version 3, with these changes:

- Always elide build metadata from version strings (e.g. with the semver string `5.4.0+g7f361a3`, don't show the bit after the + sign). Thanks [Nikhil Benesch](https://github.com/guppy-rs/guppy/pull/57) for your first contribution!
- Remove private features from the workspace-hack's Cargo.toml. This should simplify the output greatly.

### Changed

- MSRV updated to Rust 1.62.
- target-spec updated to Rust 1.66.

## [0.11.1] - 2022-12-04

### Fixed

- Fixed a panic in rare circumstances ([#38]).

[#38]: https://github.com/guppy-rs/guppy/issues/38

## [0.11.0] - 2022-11-07

### Changed

- Updated guppy to 0.15.0.

## [0.10.2] - 2022-09-30

### Changed

- Repository location update.
- MSRV updated to Rust 1.58.

Thanks to [Carol Nichols](https://github.com/carols10cents) for her contributions to this release!

## [0.10.1] - 2022-05-29

### Changed

- Dependency updates: in particular, guppy updated to 0.14.2.

## [0.10.0] - 2022-03-14

### Added

Support for [weak dependencies and namespaced features].

[weak dependencies and namespaced features]: https://rust-lang.github.io/rfcs/3143-cargo-weak-namespaced-features.html

### Changed

- Public dependency version bump: `guppy` updated to 0.14.0.
- MSRV updated to Rust 1.56.

## [0.9.0] - 2022-02-06

### Added

- `doc_cfg`-based feature labels to rustdoc.

### Changed

- Public dependency bump: guppy updated to 0.13.0.

### Fixed

- A small fix to Cargo build simulations ([#596](https://github.com/facebookincubator/cargo-guppy/issues/596)). This is not a breaking change to the hakari output because it is a bugfix.

## [0.8.1] - 2021-12-08

- Reverted the changes in version 0.7.3 because of [#524](https://github.com/facebookincubator/cargo-guppy/issues/524).

## [0.8.0] - 2021-12-06

### Added

- Support for explaining why a crate is in the workspace-hack, used by `cargo hakari explain`.

### Changed

- `VerifyErrors` now prints out information in the same format as explain---as a result, some of its APIs have
  changed.

## [0.7.3] - 2021-11-28

- Internal dependency `guppy-workspace-hack` updated to [`workspace-hack`](https://crates.io/crates/workspace-hack).

## [0.7.2] - 2021-11-27

Internal updates for `cargo-hakari 0.9.8`.

## [0.7.1] - 2021-11-25

### Added

- Support for [publishing a dummy workspace-hack](https://docs.rs/cargo-hakari/latest/cargo_hakari/publishing). This is an
  alternate publishing method that integrates better with existing workflows.
- New config option `dep-format-version`, to control `workspace-hack = ...` lines in other `Cargo.toml`s.
  - Newly initialized workspaces have `dep-format-version = "2"`.
  - Version 2 is required for the alternate publishing method.

## [0.7.0] - 2021-11-23

### Fixed

- Updated example in `README.md` now that the `cargo-guppy` repository has a workspace-hack.

### Changed

- Updated to `guppy 0.12.0`.

## [0.6.2] - 2021-10-09

### Fixed

- Backed out the [algorithmic improvement](https://github.com/facebookincubator/cargo-guppy/pull/468) from earlier
  because it didn't handle some edge cases.
- Also simulate builds with dev-dependencies disabled.
- Remove empty sections from the output.

## [0.6.1] - 2021-10-06

### Added

- Support for alternate registries through the `[registries]` section in the config.
  - This is a temporary workaround until [Cargo issue #9052](https://github.com/rust-lang/cargo/issues/9052) is resolved.

### Fixed

- [Fixed some workspace-hack contents missing in an edge case.](https://github.com/facebookincubator/cargo-guppy/pull/476)

### Optimized

- An [algorithmic improvement](https://github.com/facebookincubator/cargo-guppy/pull/468) makes computation up to 33% faster.

## [0.6.0] - 2021-10-03

### Added

- A new `UnifyTargetHost::Auto` strategy, which uses the `ReplicateTargetOnHost` strategy
  if there are internal build dependencies or proc macros in the workspace, or the `UnifyIfBoth` strategy
  if not.

### Changed

- For `UnifyTargetHost`:
  - `Auto` is the new default strategy.
  - `ReplicateTargetAsHost` has been renamed to `ReplicateTargetOnHost`.
  - `UnifyOnBoth` has been renamed to `UnifyIfBoth`.

### Fixed

- Fixed some formatting issues with `WorkspaceOps`.

## [0.5.0] - 2021-10-01

### Added

- hakari now outputs packages corresponding to the intersection of all platforms, then outputs
  any other platform-specific packages left. This simplifies the output greatly and is also more
  correct.
- A new option `final_excludes` to remove packages from the result at the end of computation.
  - This is in constract to `traversal_excludes` (renamed from `omitted_packages`) which removes
    packages both during and after computation.
- A new `cli-support` feature contains several new structs used by `cargo-hakari`.
- In `HakariBuilderSummary`, `version = "v2"` etc has been renamed to `resolver = "2"` to align with
  cargo.
  - The old options will continue to work.
- In `HakariBuilderSummary`, `traversal-excludes` and `final-excludes` are now easier to describe while
  deserializing: they now take a `workspace-members` list of names, and a `third-party` list of specifiers such as
  `{ name = "serde", version = "1" }`.
  - The resolver will now also fail if any specifiers are unmatched.

### Changed

- `omitted_packages` renamed to `traversal_excludes`.
- Because of the changes to how excludes are represented, old-style `HakariBuilderSummary` instances
  may no longer parse correctly.
- Public dependency bump: `guppy` updated to 0.11.1.
- MSRV updated to Rust 1.53.

## [0.4.1] - 2021-09-13

### Changed

- Public dependency version bump: `guppy` updated to 0.10.1.
- MSRV updated to Rust 1.51.

## [0.4.0] - 2021-09-13

(This release was never published because it was based on `guppy 0.10.0`, which was yanked.)

## [0.3.0] - 2021-03-11

### Changed

- Public dependency version bump: `guppy` updated to 0.9.0.
- `HakariCargoToml` now uses `camino`'s UTF-8 paths.
  - `HakariCargoToml::new` now accepts `impl Into<Utf8PathBuf>` rather than `impl Into<PathBuf>`.
  - `HakariCargoToml::toml_path` returns `&Utf8Path` instead of `&Path`.

## [0.2.0] - 2021-02-23

### Changed

- `hakari` now uses [`camino`](https://crates.io/crates/camino) `Utf8Path` and `Utf8PathBuf` wrappers. These wrappers
  provide type-level assertions that returned paths are valid UTF-8.
- Public dependency version bumps:
  - `proptest` updated to version 1 and the corresponding feature renamed to `proptest1`.

## [0.1.1] - 2021-02-04

### Added

- Experimental Windows support. There may still be bugs around path normalization: please [report them](https://github.com/guppy-rs/guppy/issues/new).

### Fixed

- Fixed Cargo.toml output for path dependencies.
- Return an error for non-Unicode paths instead of silently producing incorrect paths.

## [0.1.0] - 2021-02-03

Initial release.

<!-- next-url -->
[0.19.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.19.0
[0.18.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.18.0
[0.17.9]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.17.9
[0.17.8]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.17.8
[0.17.7]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.17.7
[0.17.6]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.17.6
[0.17.5]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.17.5
[0.17.4]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.17.4
[0.17.3]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.17.3
[0.17.2]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.17.2
[0.17.1]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.17.1
[0.17.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.17.0
[0.16.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.16.0
[0.15.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.15.0
[0.14.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.14.0
[0.13.2]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.13.2
[0.13.1]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.13.1
[0.13.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.13.0
[0.12.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.12.0
[0.11.1]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.11.1
[0.11.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.11.0
[0.10.2]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.10.2
[0.10.1]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.10.1
[0.10.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.10.0
[0.9.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.9.0
[0.8.1]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.8.1
[0.8.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.8.0
[0.7.3]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.7.3
[0.7.2]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.7.2
[0.7.1]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.7.1
[0.7.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.7.0
[0.6.2]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.6.2
[0.6.1]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.6.1
[0.6.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.6.0
[0.5.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.5.0
[0.4.1]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.4.1
[0.4.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.4.0
[0.3.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.3.0
[0.2.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.2.0
[0.1.1]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.1.1
[0.1.0]: https://github.com/guppy-rs/guppy/releases/tag/hakari-0.1.0
