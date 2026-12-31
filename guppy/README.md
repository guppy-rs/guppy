<!-- cargo-sync-rdme title [[ -->
# guppy
<!-- cargo-sync-rdme ]] -->
<!-- cargo-sync-rdme badge [[ -->
![License: MIT OR Apache-2.0](https://img.shields.io/crates/l/guppy.svg?)
[![crates.io](https://img.shields.io/crates/v/guppy.svg?logo=rust)](https://crates.io/crates/guppy)
[![docs.rs](https://img.shields.io/docsrs/guppy.svg?logo=docs.rs)](https://docs.rs/guppy)
[![Rust: ^1.91.0](https://img.shields.io/badge/rust-%5E1.91.0-93450a.svg?logo=rust)](https://doc.rust-lang.org/cargo/reference/manifest.html#the-rust-version-field)
<!-- cargo-sync-rdme ]] -->
[![Documentation (main)](https://img.shields.io/badge/docs-main-brightgreen)](https://guppy-rs.github.io/guppy/rustdoc/guppy/)

<!-- cargo-sync-rdme rustdoc [[ -->
Track and query Cargo dependency graphs.

`guppy` provides a Rust interface to run queries over Cargo dependency graphs. `guppy` parses
the output of  [`cargo metadata`](https://doc.rust-lang.org/cargo/commands/cargo-metadata.html),
then presents a graph interface over it.

## Types and lifetimes

The central structure exposed by `guppy` is [`PackageGraph`][crate::graph::PackageGraph]. This
represents a directed (though [not necessarily acyclic][crate::graph::Cycles]) graph where every
node is a package and every edge represents a dependency.

Other types borrow data from a `PackageGraph` and have a `'g` lifetime parameter indicating
that. A lifetime parameter named `'g` always indicates that data is borrowed from a
`PackageGraph`.

[`PackageMetadata`][crate::graph::PackageMetadata] contains information about individual
packages, such as the data in
[the `[package]` section](https://doc.rust-lang.org/cargo/reference/manifest.html#the-package-section).

For traversing the graph, `guppy` provides a few types:

* [`PackageLink`][crate::graph::PackageLink] represents both ends of a dependency edge, along
  with details about the dependency (whether it is dev-only, platform-specific, and so on).
* [`PackageQuery`][crate::graph::PackageQuery] represents the input parameters to a dependency
  traversal: a set of packages and a direction. A traversal is performed with
  [`PackageQuery::resolve`][crate::graph::PackageQuery::resolve], and fine-grained control over
  the traversal is achieved with
  [`PackageQuery::resolve_with_fn`][crate::graph::PackageQuery::resolve_with_fn].
* [`PackageSet`][crate::graph::PackageSet] represents the result of a graph traversal. This
  struct provides several methods to iterate over packages.

For some operations, `guppy` builds an auxiliary [`FeatureGraph`][crate::graph::feature::FeatureGraph]
the first time it is required. Every node in a `FeatureGraph` is a combination of a package and
a feature declared in it, and every edge is a feature dependency.

For traversing the feature graph, `guppy` provides the analogous [`FeatureQuery`][crate::graph::feature::FeatureQuery] and
[`FeatureSet`][crate::graph::feature::FeatureSet] types.

`FeatureSet` also has an [`into_cargo_set`][crate::graph::feature::FeatureSet::into_cargo_set]
method, to simulate Cargo builds. This method produces a [`CargoSet`][crate::graph::cargo::CargoSet],
which is essentially two `FeatureSet`s along with some more useful information.

`guppy`’s data structures are immutable, with some internal caches. All of `guppy`’s types are
`Send + Sync`, and all lifetime parameters are [covariant](https://github.com/sunshowers/lifetime-variance-example/).

## Optional features

* `custom-cfg-platforms`: Support for custom platforms defined by
  `rustc --print=cfg` output, through `Platform::new_custom_cfg`.
* `custom-platforms`: Support for custom platforms defined by a
  [target specification JSON](https://doc.rust-lang.org/rustc/targets/custom.html)
  file, through `Platform::new_custom`. Implies `custom-cfg-platforms`.
* `proptest1`: Support for [property-based testing](https://jessitron.com/2013/04/25/property-based-testing-what-is-it/)
  using the [`proptest`](https://altsysrq.github.io/proptest-book/intro.html) framework.
* `rayon1`: Support for parallel iterators through [Rayon](https://docs.rs/rayon/1) (preliminary work
  so far, more parallel iterators to be added in the future).
* `summaries`: Support for writing out [build summaries](https://github.com/guppy-rs/guppy/tree/main/guppy-summaries).

## Examples

Print out all direct dependencies of a package:

````rust
use guppy::{CargoMetadata, PackageId};

// `guppy` accepts `cargo metadata` JSON output. Use a pre-existing fixture for these examples.
let metadata = CargoMetadata::parse_json(include_str!("../../fixtures/small/metadata1.json")).unwrap();
let package_graph = metadata.build_graph().unwrap();

// `guppy` provides several ways to get hold of package IDs. Use a pre-defined one for this
// example.
let package_id = PackageId::new("testcrate 0.1.0 (path+file:///fakepath/testcrate)");

// The `metadata` method returns information about the package, or `None` if the package ID
// wasn't recognized.
let package = package_graph.metadata(&package_id).unwrap();

// `direct_links` returns all direct dependencies of a package.
for link in package.direct_links() {
    // A dependency link contains `from()`, `to()` and information about the specifics of the
    // dependency.
    println!("direct dependency: {}", link.to().id());
}
````

For more examples, see
[the `examples` directory](https://github.com/guppy-rs/guppy/tree/main/guppy/examples).

[crate::graph::PackageGraph]: https://docs.rs/guppy/0.19.3/guppy/graph/graph_impl/struct.PackageGraph.html "struct guppy::graph::graph_impl::PackageGraph"
[crate::graph::Cycles]: https://docs.rs/guppy/0.19.3/guppy/graph/cycles/struct.Cycles.html "struct guppy::graph::cycles::Cycles"
[crate::graph::PackageMetadata]: https://docs.rs/guppy/0.19.3/guppy/graph/graph_impl/struct.PackageMetadata.html "struct guppy::graph::graph_impl::PackageMetadata"
[crate::graph::PackageLink]: https://docs.rs/guppy/0.19.3/guppy/graph/graph_impl/struct.PackageLink.html "struct guppy::graph::graph_impl::PackageLink"
[crate::graph::PackageQuery]: https://docs.rs/guppy/0.19.3/guppy/graph/query/struct.PackageQuery.html "struct guppy::graph::query::PackageQuery"
[crate::graph::PackageQuery::resolve]: https://docs.rs/guppy/0.19.3/guppy/graph/query/struct.PackageQuery.html#method.resolve "method guppy::graph::query::PackageQuery::resolve"
[crate::graph::PackageQuery::resolve_with_fn]: https://docs.rs/guppy/0.19.3/guppy/graph/query/struct.PackageQuery.html#method.resolve_with_fn "method guppy::graph::query::PackageQuery::resolve_with_fn"
[crate::graph::PackageSet]: https://docs.rs/guppy/0.19.3/guppy/graph/resolve/struct.PackageSet.html "struct guppy::graph::resolve::PackageSet"
[crate::graph::feature::FeatureGraph]: https://docs.rs/guppy/0.19.3/guppy/graph/feature/graph_impl/struct.FeatureGraph.html "struct guppy::graph::feature::graph_impl::FeatureGraph"
[crate::graph::feature::FeatureQuery]: https://docs.rs/guppy/0.19.3/guppy/graph/feature/query/struct.FeatureQuery.html "struct guppy::graph::feature::query::FeatureQuery"
[crate::graph::feature::FeatureSet]: https://docs.rs/guppy/0.19.3/guppy/graph/feature/resolve/struct.FeatureSet.html "struct guppy::graph::feature::resolve::FeatureSet"
[crate::graph::feature::FeatureSet::into_cargo_set]: https://docs.rs/guppy/0.19.3/guppy/graph/feature/resolve/struct.FeatureSet.html#method.into_cargo_set "method guppy::graph::feature::resolve::FeatureSet::into_cargo_set"
[crate::graph::cargo::CargoSet]: https://docs.rs/guppy/0.19.3/guppy/graph/cargo/cargo_api/struct.CargoSet.html "struct guppy::graph::cargo::cargo_api::CargoSet"
<!-- cargo-sync-rdme ]] -->

## Contributing

See the [CONTRIBUTING](../CONTRIBUTING.md) file for how to help out.

## License

This project is available under the terms of either the [Apache 2.0 license](../LICENSE-APACHE) or the [MIT
license](../LICENSE-MIT).
