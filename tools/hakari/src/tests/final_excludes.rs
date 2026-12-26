// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use super::helpers::{
    OutputSection, TempWorkspace, shared_triple_builder, top_level_leaf_workspace,
};
use guppy::graph::cargo::{BuildPlatform, CargoResolverVersion};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn final_excludes_not_simulated_with_resolver_1() {
    // Hakari has to add `x` with `p`, although the only package that asks
    // for `p` is `excluded`, a final exclude that hakari never writes out.
    //
    // * `one` builds `leaf` and `excluded` with `y`, and `two` builds them
    //   without `y`. So hakari adds both of them with `y`, and then removes
    //   `excluded` from the output.
    // * `one` and `two` build `x` with `p`, because `excluded` asks for it.
    //
    // `leaf` doesn't ask for `p`, so the workspace-hack's `leaf` line by
    // itself builds `x` without `p`. Hakari finds this out by simulating a
    // build of the lines, and it has to leave `excluded` out of that build.
    // Otherwise, the build would have `x` with `p`, and hakari would never
    // add `x`.
    //
    // With version 1 of the resolver, the simulated build also has a
    // `features_only` list, whose features are turned on without building
    // their packages. `excluded` has to be left out of that list too.
    let workspace = TempWorkspace::new(
        &[
            (
                "excluded",
                r#"
                [features]
                y = []

                [dependencies]
                x = { path = "../x", features = ["p"] }
                "#,
            ),
            (
                "leaf",
                r#"
                [features]
                y = []

                [dependencies]
                x = { path = "../x" }
                "#,
            ),
            (
                "x",
                r#"
                [features]
                p = []
                "#,
            ),
        ],
        &[
            (
                "one",
                r#"
                [dependencies]
                excluded = { path = "../../third-party/excluded", features = ["y"] }
                leaf = { path = "../../third-party/leaf", features = ["y"] }
                "#,
            ),
            (
                "two",
                r#"
                [dependencies]
                excluded = { path = "../../third-party/excluded" }
                leaf = { path = "../../third-party/leaf" }
                "#,
            ),
        ],
    );
    let graph = workspace.graph();
    let excluded = graph
        .packages()
        .find(|package| package.name() == "excluded")
        .expect("excluded is in the graph");
    let mut builder = shared_triple_builder(&graph, &[None]);
    builder
        .set_resolver(CargoResolverVersion::V1)
        .add_final_excludes([excluded.id()])
        .expect("excluded is known to the graph");
    assert_eq!(
        OutputSection::all(&builder.compute()),
        [OutputSection {
            triple: None,
            build_platform: BuildPlatform::Target,
            packages: BTreeMap::from([
                ("leaf", BTreeSet::from(["y"])),
                ("x", BTreeSet::from(["p"])),
            ]),
        }],
    );
}

#[test]
fn final_excludes_not_simulated_on_platform() {
    // This is like `top_level_lines_simulated_on_platform_without_section`,
    // except `leaf` is a final exclude, so hakari never writes it out. That
    // means that on Linux, `x` is always built with `p`, and there's nothing
    // to unify.
    let workspace = top_level_leaf_workspace("cfg(unix)", "", "");
    let graph = workspace.graph();
    let leaf = graph
        .packages()
        .find(|package| package.name() == "leaf")
        .expect("leaf is in the graph");
    let mut builder = shared_triple_builder(&graph, &[None]);
    builder
        .add_final_excludes([leaf.id()])
        .expect("leaf is known to the graph");

    let hakari = builder.clone().compute();
    assert_eq!(OutputSection::all(&hakari), [], "there's nothing to unify");
    // The workspace-hack is already empty, so there's no need to write it.
    assert!(
        builder.verify().is_ok(),
        "an empty workspace-hack passes verification"
    );
}

#[test]
fn dependencies_of_final_excludes_not_added() {
    // The output should be empty, even though `leaf` depends on `x` without
    // `p`.
    //
    // * `x` is always built with `p`, because `one` and `two` ask for it.
    // * `one` builds `leaf` with `y`, and `two` builds it without `y`. But
    //   `leaf` is a final exclude, so hakari never writes it out.
    //
    // The workspace-hack has no `leaf` line, so nothing in it builds `x`
    // without `p`.
    let workspace = TempWorkspace::new(
        &[
            (
                "leaf",
                r#"
                [features]
                y = []

                [dependencies]
                x = { path = "../x" }
                "#,
            ),
            (
                "x",
                r#"
                [features]
                p = []
                "#,
            ),
        ],
        &[
            (
                "one",
                r#"
                [dependencies]
                leaf = { path = "../../third-party/leaf", features = ["y"] }
                x = { path = "../../third-party/x", features = ["p"] }
                "#,
            ),
            (
                "two",
                r#"
                [dependencies]
                leaf = { path = "../../third-party/leaf" }
                x = { path = "../../third-party/x", features = ["p"] }
                "#,
            ),
        ],
    );
    let graph = workspace.graph();
    let leaf = graph
        .packages()
        .find(|package| package.name() == "leaf")
        .expect("leaf is in the graph");
    let mut builder = shared_triple_builder(&graph, &[None]);
    builder
        .add_final_excludes([leaf.id()])
        .expect("leaf is known to the graph");
    assert_eq!(OutputSection::all(&builder.compute()), []);
}
