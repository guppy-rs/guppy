// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use super::helpers::{
    ComputedBuild, OutputSection, SHARED_TRIPLE, TempWorkspace, shared_triple_builder,
};
use guppy::graph::cargo::BuildPlatform;
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn shared_output_simulated_on_input_that_added_nothing() {
    // * With `my_flag`:
    //   * `leaf` is built both with and without `y`, so hakari adds it to
    //     the output with `y`.
    //   * `x` is always built with `p`.
    // * Without `my_flag`:
    //   * `leaf` isn't built at all.
    //   * `x` is always built with `p`.
    //
    // At this point, only `leaf` needs to be in the output. But Cargo can't
    // limit a `[target.<triple>]` section to builds with `my_flag`, so
    // `leaf` is now built without `my_flag` too. There, its `y` feature
    // turns on `x` without `p`:
    //
    // * Building `one` builds `x` with `p`, because `one` asks for it.
    // * Building `two` builds `x` without `p`, because only `leaf` asks for
    //   `x`.
    //
    // So hakari must add `x` with `p` to the output as well. It can only
    // find that out by simulating the output without `my_flag`.
    let workspace = TempWorkspace::new(
        &[
            (
                "leaf",
                r#"
                [features]
                y = ["dep:x"]

                [dependencies]
                x = { path = "../x", optional = true }

                [target.'cfg(my_flag)'.dependencies]
                x = { path = "../x", optional = true, features = ["p"] }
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
                x = { path = "../../third-party/x", features = ["p"] }

                [target.'cfg(my_flag)'.dependencies]
                leaf = { path = "../../third-party/leaf", features = ["y"] }
                "#,
            ),
            (
                "two",
                r#"
                [target.'cfg(my_flag)'.dependencies]
                leaf = { path = "../../third-party/leaf" }
                "#,
            ),
        ],
    );
    workspace.assert_output_verifies(
        &[None, Some("my_flag")],
        &[OutputSection {
            triple: Some(SHARED_TRIPLE),
            build_platform: BuildPlatform::Target,
            packages: BTreeMap::from([
                ("leaf", BTreeSet::from(["y"])),
                ("x", BTreeSet::from(["p"])),
            ]),
        }],
    );
}

#[test]
fn shared_output_gains_features_from_every_input() {
    // * With `flag_a`:
    //   * `one` builds `x` with `p`, and `two` builds it with `q`, so
    //     hakari adds `x` to the output with `p` and `q`.
    // * With `flag_b`:
    //   * `one` builds `x` with `r`.
    //   * `two` doesn't build `x` at all.
    //
    // At this point, `x` is only in the output because of `flag_a`. But
    // Cargo can't limit a `[target.<triple>]` section to builds with
    // `flag_a`, so the output's `p` and `q` now apply with `flag_b` too:
    //
    // * Building `one` builds `x` with `p`, `q`, and `r`, because `one`
    //   still asks for `r`.
    // * Building `two` builds `x` with `p` and `q`, because only the output
    //   asks for `x`.
    //
    // So hakari must add `r` to the output as well.
    let workspace = TempWorkspace::new(
        &[(
            "x",
            r#"
            [features]
            p = []
            q = []
            r = []
            "#,
        )],
        &[
            (
                "one",
                r#"
                [target.'cfg(flag_a)'.dependencies]
                x = { path = "../../third-party/x", features = ["p"] }

                [target.'cfg(flag_b)'.dependencies]
                x = { path = "../../third-party/x", features = ["r"] }
                "#,
            ),
            (
                "two",
                r#"
                [target.'cfg(flag_a)'.dependencies]
                x = { path = "../../third-party/x", features = ["q"] }
                "#,
            ),
        ],
    );
    workspace.assert_output_verifies(
        &[Some("flag_a"), Some("flag_b")],
        &[OutputSection {
            triple: Some(SHARED_TRIPLE),
            build_platform: BuildPlatform::Target,
            packages: BTreeMap::from([("x", BTreeSet::from(["p", "q", "r"]))]),
        }],
    );
}

#[test]
fn shared_output_gains_features_through_another_input() {
    // * On every platform:
    //   * `one` builds `x` without `q`, and `two` builds it with `q`, so
    //     hakari adds `x` with `q` to the output. The workspace has proc
    //     macros, so hakari adds it for both the target and the host.
    // * With `flag_b`:
    //   * `mac-one` builds `leaf` without `y`, and `mac-two` builds it with
    //     `y`. Both are proc macros, so hakari adds `leaf` with `y` to the
    //     output, but only for the host.
    // * With `flag_a`:
    //   * `leaf` isn't built at all.
    //
    // At this point, `x` has the same features on the target and the host.
    // But Cargo can't limit a `[target.<triple>]` section to builds with
    // `flag_b`, so `leaf` is now built with `flag_a` too. There, `leaf`
    // turns on `x`'s `r` feature:
    //
    // * On the host, `x` is built with `q` and `r`.
    // * On the target, `x` is built with `q`, because `leaf` isn't there.
    //
    // So hakari must add `r` for both the target and the host, even though
    // it already added `x` because of builds with `flag_a`.
    let workspace = TempWorkspace::new(
        &[
            (
                "leaf",
                r#"
                [features]
                y = []

                [target.'cfg(flag_a)'.dependencies]
                x = { path = "../x", features = ["r"] }
                "#,
            ),
            (
                "via-q",
                r#"
                [dependencies]
                x = { path = "../x", features = ["q"] }
                "#,
            ),
            (
                "x",
                r#"
                [features]
                q = []
                r = []
                "#,
            ),
        ],
        &[
            (
                "mac-one",
                r#"
                [lib]
                proc-macro = true

                [target.'cfg(flag_b)'.dependencies]
                leaf = { path = "../../third-party/leaf" }
                "#,
            ),
            (
                "mac-two",
                r#"
                [lib]
                proc-macro = true

                [target.'cfg(flag_b)'.dependencies]
                leaf = { path = "../../third-party/leaf", features = ["y"] }
                "#,
            ),
            (
                "one",
                r#"
                [dependencies]
                x = { path = "../../third-party/x" }
                "#,
            ),
            (
                "two",
                r#"
                [dependencies]
                via-q = { path = "../../third-party/via-q" }
                "#,
            ),
        ],
    );
    workspace.assert_output_verifies(
        &[Some("flag_a"), Some("flag_b")],
        &[
            OutputSection {
                triple: None,
                build_platform: BuildPlatform::Target,
                packages: BTreeMap::from([("x", BTreeSet::from(["q"]))]),
            },
            OutputSection {
                triple: None,
                build_platform: BuildPlatform::Host,
                packages: BTreeMap::from([("x", BTreeSet::from(["q"]))]),
            },
            OutputSection {
                triple: Some(SHARED_TRIPLE),
                build_platform: BuildPlatform::Target,
                packages: BTreeMap::from([("x", BTreeSet::from(["r"]))]),
            },
            OutputSection {
                triple: Some(SHARED_TRIPLE),
                build_platform: BuildPlatform::Host,
                packages: BTreeMap::from([
                    ("leaf", BTreeSet::from(["y"])),
                    ("x", BTreeSet::from(["r"])),
                ]),
            },
        ],
    );
}

#[test]
fn different_features_across_inputs_not_unified() {
    // * With `flag_a`, `one` builds `x` with `p`.
    // * With `flag_b`, `one` builds `x` with `q`.
    //
    // `x` is built with two different sets of features, but never on the
    // same platform. So there's nothing to unify, even though both
    // platforms have the same triple.
    let workspace = TempWorkspace::new(
        &[(
            "x",
            r#"
            [features]
            p = []
            q = []
            "#,
        )],
        &[(
            "one",
            r#"
            [target.'cfg(flag_a)'.dependencies]
            x = { path = "../../third-party/x", features = ["p"] }

            [target.'cfg(flag_b)'.dependencies]
            x = { path = "../../third-party/x", features = ["q"] }
            "#,
        )],
    );
    let flags = [Some("flag_a"), Some("flag_b")];
    let graph = workspace.graph();
    let hakari = shared_triple_builder(&graph, &flags).compute();
    assert_eq!(
        ComputedBuild::all(&hakari),
        [
            ComputedBuild {
                flags: vec!["flag_a"],
                package: "x",
                target_features: vec![BTreeSet::from(["p"])],
                host_features: vec![],
            },
            ComputedBuild {
                flags: vec!["flag_b"],
                package: "x",
                target_features: vec![BTreeSet::from(["q"])],
                host_features: vec![],
            },
        ],
        "x is built one way on each input platform"
    );

    workspace.assert_output_verifies(&flags, &[]);
}
