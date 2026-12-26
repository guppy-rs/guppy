<!-- cargo-sync-rdme title [[ -->
# target-spec-miette
<!-- cargo-sync-rdme ]] -->
<!-- cargo-sync-rdme badge [[ -->
![License: MIT OR Apache-2.0](https://img.shields.io/crates/l/target-spec-miette.svg?)
[![crates.io](https://img.shields.io/crates/v/target-spec-miette.svg?logo=rust)](https://crates.io/crates/target-spec-miette)
[![docs.rs](https://img.shields.io/docsrs/target-spec-miette.svg?logo=docs.rs)](https://docs.rs/target-spec-miette)
[![Rust: ^1.91.0](https://img.shields.io/badge/rust-%5E1.91.0-93450a.svg?logo=rust)](https://doc.rust-lang.org/cargo/reference/manifest.html#the-rust-version-field)
<!-- cargo-sync-rdme ]] -->
[![Documentation (main)](https://img.shields.io/badge/docs-main-purple)](https://guppy-rs.github.io/guppy/rustdoc/target_spec_miette/)
[![Changelog](https://img.shields.io/badge/changelog-latest-blue)](CHANGELOG.md)

<!-- cargo-sync-rdme rustdoc [[ -->
Integrate [target-spec](https://crates.io/crates/target-spec) errors with [miette](https://docs.rs/miette).

This crate has implementations of `Diagnostic` for the various kinds of errors that target-spec
produces. This can be used to pretty-print errors returned by target-spec.

### Features

* `fixtures`: Include [a set of fixtures][crate::fixtures] for testing
  downstream users against. This feature is disabled by default.

### Minimum supported Rust version

The minimum supported Rust version (MSRV) is **Rust 1.91**.

While this crate is in pre-release status (0.x), the MSRV may be bumped in
patch releases.

[crate::fixtures]: https://docs.rs/target-spec-miette/0.4.8/target_spec_miette/fixtures/index.html "mod target_spec_miette::fixtures"
<!-- cargo-sync-rdme ]] -->

## Contributing

See the [CONTRIBUTING](../CONTRIBUTING.md) file for how to help out.

## License

This project is available under the terms of either the [Apache 2.0 license](../LICENSE-APACHE) or the [MIT
license](../LICENSE-MIT).
