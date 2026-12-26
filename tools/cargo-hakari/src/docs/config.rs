// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Configuration for `cargo hakari`.
//!
//! # Configuration file location
//!
//! The default config path for cargo-hakari versions 0.9.8 or above is `.config/hakari.toml`,
//! relative to the root of the workspace. Previous versions used `.guppy/hakari.toml`, which
//! continues to be supported as a fallback.
//!
//! # Common options
//!
//! ## hakari-package
//!
//! The name of the hakari-managed crate in the workspace. Must be specified. For example:
//!
//! ```toml
//! hakari-package = "my-workspace-hack"
//! ```
//!
//! ## resolver
//!
//! The version of the Cargo feature resolver to use. Version 2 is highly recommended.
//! For more, see this [Rust blog post](https://blog.rust-lang.org/2021/03/25/Rust-1.51.0.html#cargos-new-feature-resolver).
//!
//! Defaults to "1", but `.config/hakari.toml` files created by `cargo hakari init` set it to "2".
//!
//! ```toml
//! resolver = "2"
//! ```
//!
//! ## dep-format-version
//!
//! The format version to use.
//!
//! Possible values:
//! * *"1"*: `workspace-hack = { path = ...}` in other `Cargo.toml` files. (Note the lack of a
//!   trailing space.)
//! * *"2"*: `workspace-hack = { version = "0.1", path = ... }` in other `Cargo.toml` files. This is
//!   required for the advanced setup documented in the [Publishing](crate::publishing) section.
//! * *"3"*: Has the following changes:
//!   - Simplifies workspace-hack output by eliding private and other non-root features from its
//!     `Cargo.toml`.
//!   - Elides build metadata from version strings in the workspace-hack's `Cargo.toml`. (Cargo
//!     warns if build metadata is added to version strings.)
//! * *"4"*: Fixes dependency name sorting in the workspace-hack's `Cargo.toml` to always be
//!   alphabetical. Previously, dependencies would sometimes not be sorted correctly.
//!
//! Defaults to "1", but
//! - starting `cargo hakari 0.9.8`, `.config/hakari.toml` files created by
//!   `cargo hakari init` set it to "2".
//! - starting `cargo hakari 0.9.18`, `.config/hakari.toml` files created by
//!   `cargo hakari init` set it to "3".
//! - starting `cargo hakari 0.9.22`, `.config/hakari.toml` files created by
//!   `cargo hakari init` set it to "4".
//!
//! In general, it is best to be on the latest version.
//!
//! ```toml
//! dep-format-version = "4"
//! ```
//!
//! ## workspace-hack-line-style
//!
//! Style of `workspace-hack` lines to output. After changing this, you must run:
//!
//! ```sh
//! cargo hakari remove-deps
//! cargo hakari manage-deps
//! ```
//!
//! Possible values:
//! * *"full"*: `my-workspace-hack = { version = "0.1", path = ... }`.
//! * *"version-only"*: `my-workspace-hack = { version = "0.1" }`.
//! * *"workspace-dotted"*: `my-workspace-hack.workspace = true`.
//!
//! For more about this, see the [`[patch]` directive](crate::patch_directive) section.
//!
//! ## platforms
//!
//! Platforms to run specific queries on.
//!
//! By default, `cargo hakari` produces the minimal set of features that can be unified across
//! all possible platforms. However, in practice, most developers on a codebase use one of a
//! few platforms. `cargo hakari` can run specific queries for a few platforms, producing better
//! results for them.
//!
//! Defaults to an empty list.
//!
//! ```toml
//! ## Unify features on x86_64 Linux, Mac and Windows.
//! platforms = [
//!      "x86_64-unknown-linux-gnu",
//!      "x86_64-apple-darwin",
//!      "x86_64-pc-windows-msvc",
//! ]
//! ```
//!
//! ### Platforms with custom flags
//!
//! Suppose that you build with `--cfg tracing_unstable`, so that you can use
//! `tracing-core`'s `valuable` feature. `cargo hakari` doesn't read `RUSTFLAGS`
//! or `.cargo/config.toml`, so it thinks that the `valuable` crate is never
//! built. It leaves `valuable` out of the workspace-hack, and Cargo may end up
//! building it more than once.
//!
//! To fix this, write the platform as a table and list your flags in it:
//!
//! ```toml
//! platforms = [
//!      ## Builds without the flag. Remove this if you always use the flag, and
//!      ## never pass in --target to Cargo.
//!      "x86_64-unknown-linux-gnu",
//!      ## Builds with --cfg tracing_unstable.
//!      { triple = "x86_64-unknown-linux-gnu", flags = ["tracing_unstable"] },
//! ]
//! ```
//!
//! Some notes:
//!
//! * In `flags`, leave out the `--cfg`: write "tracing_unstable"`, not
//!   `"--cfg tracing_unstable"`.
//! * For a flag with a value, such as `--cfg getrandom_backend="custom"`,
//!   write `flags = ['getrandom_backend="custom"']`. With single quotes on the
//!   outside, you don't have to escape the double quotes.
//! * If you list a triple twice, both entries share the
//!   `[target.x86_64-unknown-linux-gnu.dependencies]` section of the
//!   workspace-hack's `Cargo.toml`. This means that Cargo may build `valuable`
//!   even when the flag is off.
//! * If you pass in `--target` to Cargo (or set
//!   `build.target` in `.cargo/config.toml`), list the platform both with and
//!   without your flags, even if you always use them. With `--target`, Cargo
//!   doesn't use your `RUSTFLAGS` for proc macros, build scripts, and their
//!   dependencies, but `cargo hakari` assumes that a platform's flags apply to
//!   everything. Even with both entries, `cargo hakari` can miss a dependency
//!   that's only built in two ways because your own crates use the flag and
//!   your proc macros don't.
//! * If your `RUSTFLAGS` turn off debug assertions, set
//!   `debug-assertions = false` in the table. Some options turn them off as a
//!   side effect, such as `-C opt-level=3`. This only matters if a crate in
//!   your build has dependencies behind `cfg(debug_assertions)`, which is rare.
//!
//! ### Platforms with target features
//!
//! Some crates have sections like `[target.'cfg(target_feature =
//! "avx2")'.dependencies]` in their `Cargo.toml`. Cargo only builds the
//! dependencies in this section if the `avx2` _target feature_ is on. By
//! default, `cargo hakari` doesn't know whether it's on, so it can add these
//! dependencies to the workspace-hack, and then Cargo builds them even with
//! `avx2` off.
//!
//! To fix this, write your platform as a table, and set `target-features` to a
//! list of every target feature that's on in your builds:
//!
//! ```toml
//! platforms = [
//!      ## These are the target features that Rust turns on by default.
//!      { triple = "x86_64-unknown-linux-gnu", target-features = ["fxsr", "sse", "sse2"] },
//! ]
//! ```
//!
//! Possible values:
//! * *A list of names*: Exactly these target features are on, and all others
//!   are off. Include the ones that Rust turns on by default, and write each
//!   name without a `+` or `-`. Note that the target features themselves are
//!   not currently validated by hakari.
//! * *"all"*: Every target feature is on.
//! * *"unknown"*: `cargo hakari` treats every target feature as both on and
//!   off. This is the default, including for platforms written as a plain
//!   string.
//!
//! As with flags, `cargo hakari` assumes that your list applies to everything
//! in your build. But if you pass in `--target` to Cargo (or set
//! `build.target`), proc macros, build scripts, and their dependencies are
//! built without options like `-C target-cpu`, so they get the target features
//! that Rust turns on by default. If your list is different from the default
//! one, add a second entry for the platform with the default list. As with
//! flags, `cargo hakari` can still miss some dependencies.
//!
//! To find out which target features to list, run `rustc --print=cfg` with your
//! platform's triple as `--target`, and with the same `-C` options that you
//! build with. For example, if you build with `-C target-cpu=x86-64-v3`:
//!
//! ```sh
//! rustc --print=cfg --target x86_64-unknown-linux-gnu -C target-cpu=x86-64-v3
//! ```
//!
//! Add the name from each `target_feature="..."` line to the list.
//!
//! ## traversal-excludes
//!
//! Crates to exclude while traversing the dependency graph.
//!
//! Packages specified in `traversal-excludes` will be omitted while searching for dependencies.
//! These packages will not be included in the final output. Any transitive dependencies of
//! these packages will not be included in the final result, unless those dependencies are reachable
//! from other crates.
//!
//! Workspace crates excluded from traversals will not depend on the workspace-hack crate, and
//! `cargo hakari manage-deps` will *remove* dependency edges rather than adding them.
//!
//! This is generally useful for crates that have mutually exclusive features, and that turn on
//! mutually exclusive features in their transitive dependencies.
//!
//! Defaults to an empty set.
//!
//! ```toml
//! [traversal-excludes]
//! workspace-members = ["my-crate", "my-other-crate"]
//! third-party = [
//!     ## Third-party crates accept semver ranges.
//!     { name = "mutually-exclusive-crate", version = "1.0" },
//!
//!     ## The version specifier can be skipped to include all versions of a crate.
//!     ## (Cryptography-related crates often use features to switch on different backends.)
//!     { name = "my-cryptography" },
//!
//!     ## Git and path dependencies can also be specified
//!     { name = "git-dependency", git = "https://github.com/my-org/git-dependency" },
//!     { name = "path-dependency", path = "../my/path/dependency" }
//! ]
//! ```
//!
//! ## final-excludes
//!
//! Crates to remove at the end of computation.
//!
//! Unlike `traversal-excludes`, this only leaves out the listed packages. Their
//! dependencies are still added to the workspace-hack if your workspace builds
//! them with more than one feature set.
//!
//! Workspace crates excluded from the final output will not depend on the workspace-hack crate, and
//! `cargo hakari manage-deps` will *remove* dependency edges rather than adding them.
//!
//! This is generally useful for crates that have mutually exclusive features.
//!
//! This accepts configuration in the same format as `traversal-excludes` above.
//!
//! Defaults to an empty set.
//!
//! ```toml
//! [final-excludes]
//! workspace-members = ["my-crate", "your-crate"]
//! third-party = [
//!     ## The "fail" crate uses the "failpoints" feature to enable random errors at runtime.
//!     ## It is a good candidate for exclusion from the final output.
//!     { name = "fail" },
//!
//!     ## Version specifiers and git/path dependencies work similarly to traversal-excludes
//!     ## above.
//! ]
//! ```
//!
//! ### A note on structural excludes
//!
//! Separately from these options, third-party crates that would form a
//! dependency cycle are excluded from the output automatically. These are
//! called _structural excludes_. For more, see [Crates that depend on the
//! workspace-hack](crate::patch_directive#crates-that-depend-on-the-workspace-hack).
//!
//! ## registries
//!
//! Alternate registries,
//! [in the same format](https://doc.rust-lang.org/cargo/reference/registries.html) as
//! `.cargo/config.toml`.
//!
//! This is a temporary workaround until [Cargo issue #9052](https://github.com/rust-lang/cargo/issues/9052)
//! is resolved.
//!
//! Defaults to an empty set.
//!
//! ```toml
//! [registries]
//! my-registry = { index = "https://my-intranet:8080/git/index" }
//! ```
//!
//! # Output options
//!
//! ## exact-versions
//!
//! By default, the workspace-hack crate's `Cargo.toml` file will contain a semver range. With
//! `exact-versions` turned on, the exact version currently in use will be output.
//!
//! This is most useful for situations where the `Cargo.lock` file is checked in, and if
//! version numbers are kept in sync across `Cargo.toml` and `Cargo.lock`. This includes some
//! configurations of [Dependabot](https://dependabot.com/).
//!
//! Defaults to false.
//!
//! ```toml
//! exact-versions = true
//! ```
//!
//! # Advanced options
//!
//! ## unify-target-host
//!
//! Controls unification across target and host platforms.
//!
//! If the same dependency is built on both the target and host platforms, this option controls
//! whether and how they should be unified.
//!
//! The possible options are `"none"`, `"auto"`, `"unify-if-both"`, and
//! `"replicate-target-on-host"`. For more about these options, see the documentation for
//! [`UnifyTargetHost`](hakari::UnifyTargetHost).
//!
//! Defaults to `"auto"`.
//!
//! ```toml
//! unify-target-host = "replicate-target-on-host"
//! ```
//!
//! ## output-single-feature
//!
//! By default, `cargo hakari` only outputs lines corresponding to third-party dependencies which
//! are built with at least two different sets of features. Setting this option to true will
//! cause `cargo hakari` to output lines corresponding to dependencies built with just one set
//! of features.
//!
//! This is generally not needed but may be useful in some situations.
//!
//! Defaults to false.
//!
//! ```toml
//! output-single-feature = true
//! ```
