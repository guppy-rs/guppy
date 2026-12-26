// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use super::helpers::{
    OutputSection, SHARED_TRIPLE, TempWorkspace, shared_triple_builder, top_level_leaf_workspace,
};
use guppy::{
    graph::cargo::{BuildPlatform, CargoResolverVersion},
    platform::{Platform, TargetFeatures},
};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn top_level_lines_simulated_on_platform_without_section() {
    // * On platforms that aren't Unix:
    //   * `one` builds `leaf` with `y`, and `two` builds it without `y`, so
    //     hakari adds `leaf` with `y` to the top-level section.
    //   * `x` is always built without `p`.
    // * On Linux:
    //   * `leaf` is always built with `y`.
    //   * `x` is always built with `p`.
    //
    // At this point, there's no Linux section. But the top-level section
    // applies to Linux too:
    //
    // * Building `one` or `two` builds `x` with `p`, because they ask for it.
    // * Building the workspace-hack builds `x` without `p`, because only
    //   `leaf` asks for `x`.
    //
    // So hakari must add `x` with `p` to the Linux section. It can only find
    // that out by simulating the top-level section on Linux.
    let workspace = top_level_leaf_workspace("cfg(unix)", "", "");
    workspace.assert_output_verifies(
        &[None],
        &[
            OutputSection {
                triple: None,
                build_platform: BuildPlatform::Target,
                packages: BTreeMap::from([("leaf", BTreeSet::from(["y"]))]),
            },
            OutputSection {
                triple: Some(SHARED_TRIPLE),
                build_platform: BuildPlatform::Target,
                packages: BTreeMap::from([("x", BTreeSet::from(["p"]))]),
            },
        ],
    );
}

#[test]
fn top_level_lines_simulated_on_platform_with_section() {
    // This is like `top_level_lines_simulated_on_platform_without_section`,
    // except on Linux, `one` also builds `z` with `q`, and `two` builds it
    // without `q`. So hakari adds `z` with `q` to the Linux section.
    //
    // The Linux section doesn't build `x` by itself. So hakari can only find
    // out that `x` must be in it by simulating it together with the top-level
    // section.
    let workspace = top_level_leaf_workspace(
        "cfg(unix)",
        r#"z = { path = "../../third-party/z", features = ["q"] }"#,
        r#"z = { path = "../../third-party/z" }"#,
    );
    workspace.assert_output_verifies(
        &[None],
        &[
            OutputSection {
                triple: None,
                build_platform: BuildPlatform::Target,
                packages: BTreeMap::from([("leaf", BTreeSet::from(["y"]))]),
            },
            OutputSection {
                triple: Some(SHARED_TRIPLE),
                build_platform: BuildPlatform::Target,
                packages: BTreeMap::from([
                    ("x", BTreeSet::from(["p"])),
                    ("z", BTreeSet::from(["q"])),
                ]),
            },
        ],
    );
}

#[test]
fn top_level_and_platform_lines_simulated_together() {
    // This is like `top_level_lines_simulated_on_platform_without_section`,
    // except on Linux, `one` also builds `via-p` with `q`, and `two` builds it
    // without `q`. So hakari adds `via-p` with `q` to the Linux section.
    //
    // On Linux, the top-level section by itself builds `x` without `p`. But
    // `via-p` turns on `p`, so the top-level and Linux sections together build
    // `x` with `p`. This is the same as `one` and `two`, so `x` doesn't need to
    // be in the Linux section.
    let workspace = top_level_leaf_workspace(
        "cfg(unix)",
        r#"via-p = { path = "../../third-party/via-p", features = ["q"] }"#,
        r#"via-p = { path = "../../third-party/via-p" }"#,
    );
    workspace.assert_output_verifies(
        &[None],
        &[
            OutputSection {
                triple: None,
                build_platform: BuildPlatform::Target,
                packages: BTreeMap::from([("leaf", BTreeSet::from(["y"]))]),
            },
            OutputSection {
                triple: Some(SHARED_TRIPLE),
                build_platform: BuildPlatform::Target,
                packages: BTreeMap::from([("via-p", BTreeSet::from(["q"]))]),
            },
        ],
    );
}

#[test]
fn top_level_lines_simulated_with_flags() {
    // This is like `top_level_lines_simulated_on_platform_without_section`,
    // except `one` and `two` ask for more features with `my_flag` rather than
    // on Unix.
    let workspace = top_level_leaf_workspace("cfg(my_flag)", "", "");
    workspace.assert_output_verifies(
        &[Some("my_flag")],
        &[
            OutputSection {
                triple: None,
                build_platform: BuildPlatform::Target,
                packages: BTreeMap::from([("leaf", BTreeSet::from(["y"]))]),
            },
            OutputSection {
                triple: Some(SHARED_TRIPLE),
                build_platform: BuildPlatform::Target,
                packages: BTreeMap::from([("x", BTreeSet::from(["p"]))]),
            },
        ],
    );
}

#[test]
fn top_level_lines_simulated_on_each_input_separately() {
    // * Without any flags:
    //   * `one` builds `leaf` with `y`, and `two` builds it without `y`, so
    //     hakari adds `leaf` with `y` to the top-level section.
    // * With `flag_a`:
    //   * `leaf` is always built with `y`.
    //   * `x` is always built with `p`, because `leaf` asks for it.
    // * With `flag_b`:
    //   * `leaf` is always built with `y`.
    //   * `x` is always built with `q`, because `leaf` asks for it.
    //
    // The top-level section also builds `x` with `p` if `flag_a` is set, and
    // with `q` if `flag_b` is set. So `x` doesn't need to be in the output.
    // Hakari would only add it if it mixed up the results for `flag_a` and
    // `flag_b`, which have the same triple.
    let workspace = TempWorkspace::new(
        &[
            (
                "leaf",
                r#"
                [features]
                y = []

                [target.'cfg(flag_a)'.dependencies]
                x = { path = "../x", features = ["p"] }

                [target.'cfg(flag_b)'.dependencies]
                x = { path = "../x", features = ["q"] }
                "#,
            ),
            (
                "x",
                r#"
                [features]
                p = []
                q = []
                "#,
            ),
        ],
        &[
            (
                "one",
                r#"
                [dependencies]
                leaf = { path = "../../third-party/leaf", features = ["y"] }
                "#,
            ),
            (
                "two",
                r#"
                [dependencies]
                leaf = { path = "../../third-party/leaf" }

                [target.'cfg(any(flag_a, flag_b))'.dependencies]
                leaf = { path = "../../third-party/leaf", features = ["y"] }
                "#,
            ),
        ],
    );
    workspace.assert_output_verifies(
        &[Some("flag_a"), Some("flag_b")],
        &[OutputSection {
            triple: None,
            build_platform: BuildPlatform::Target,
            packages: BTreeMap::from([("leaf", BTreeSet::from(["y"]))]),
        }],
    );
}

#[test]
fn top_level_lines_with_resolver_1() {
    // `excluded` is a final exclude, so hakari never writes it out.
    //
    // * On every platform:
    //   * `one` builds `leaf` with `y`, and `two` builds it without `y`, so
    //     hakari adds `leaf` with `y` to the top-level section.
    //   * `one` and `two` build `x` with `p` and `q`, because `leaf` asks for
    //     `p` and `excluded` asks for `q`.
    // * On Linux:
    //   * `three` builds `x` without any features, so hakari adds `x` with
    //     `p` and `q` to the Linux section.
    //
    // On other platforms, the top-level section by itself builds `x` with only
    // `p`. But version 1 of the resolver turns on the features listed in the
    // Linux section on every platform, so `x` is still built with `p` and `q`.
    // So `x` doesn't need to be in the top-level section or the Windows one.
    for (section, build_platform) in [
        ("dependencies", BuildPlatform::Target),
        ("build-dependencies", BuildPlatform::Host),
    ] {
        let one = format!(
            r#"
            [{section}]
            excluded = {{ path = "../../third-party/excluded", features = ["y"] }}
            leaf = {{ path = "../../third-party/leaf", features = ["y"] }}
            "#
        );
        let two = format!(
            r#"
            [{section}]
            excluded = {{ path = "../../third-party/excluded" }}
            leaf = {{ path = "../../third-party/leaf" }}
            "#
        );
        let three = format!(
            r#"
            [target.'cfg(unix)'.{section}]
            x = {{ path = "../../third-party/x" }}
            "#
        );
        let workspace = TempWorkspace::new(
            &[
                (
                    "excluded",
                    r#"
                    [features]
                    y = []

                    [dependencies]
                    x = { path = "../x", features = ["q"] }
                    "#,
                ),
                (
                    "leaf",
                    r#"
                    [features]
                    y = []

                    [dependencies]
                    x = { path = "../x", features = ["p"] }
                    "#,
                ),
                (
                    "x",
                    r#"
                    [features]
                    p = []
                    q = []
                    "#,
                ),
            ],
            &[("one", &one), ("three", &three), ("two", &two)],
        );
        let graph = workspace.graph();
        let excluded = graph
            .packages()
            .find(|package| package.name() == "excluded")
            .expect("excluded is in the graph");
        let mut builder = shared_triple_builder(&graph, &[None]);
        builder
            .set_platforms([SHARED_TRIPLE, "x86_64-pc-windows-msvc"].map(|triple| {
                Platform::new(triple, TargetFeatures::Unknown).expect("triple is known")
            }))
            .expect("platforms are valid")
            .add_final_excludes([excluded.id()])
            .expect("excluded is known to the graph");
        for resolver in [CargoResolverVersion::V1, CargoResolverVersion::V1Install] {
            builder.set_resolver(resolver);
            assert_eq!(
                OutputSection::all(&builder.clone().compute()),
                [
                    OutputSection {
                        triple: None,
                        build_platform,
                        packages: BTreeMap::from([("leaf", BTreeSet::from(["y"]))]),
                    },
                    OutputSection {
                        triple: Some(SHARED_TRIPLE),
                        build_platform,
                        packages: BTreeMap::from([("x", BTreeSet::from(["p", "q"]))]),
                    },
                ],
                "for [{section}] with resolver {resolver:?}",
            );
        }
    }
}

#[test]
fn platform_lines_not_built_on_other_platforms_with_resolver_1() {
    // Hakari should only add `x` to the workspace-hack's Linux section, not
    // to the top-level one.
    //
    // * On every platform, `three` builds `x` without any features.
    // * On Linux, `one` also builds `x` with `p`, and `two` builds it with
    //   `q`. So hakari adds `x` with `p` and `q` to the Linux section.
    //
    // With version 1 of the resolver, Cargo turns on `p` and `q` on other
    // platforms too, because the Linux section lists them. But Cargo
    // doesn't build `x` there because of that section. So `three` is still
    // the only member that builds `x` there, and there's nothing to unify.
    //
    // Hakari also simulates building the lines that it adds, and that
    // simulation has to treat the section the same way. If it built the
    // Linux section's `x` line on every platform, it would see `x` with `p`
    // and `q` next to `three`'s `x` without features, and add a top-level
    // line.
    let workspace = TempWorkspace::new(
        &[(
            "x",
            r#"
            [features]
            p = []
            q = []
            "#,
        )],
        &[
            (
                "one",
                r#"
                [target.'cfg(unix)'.dependencies]
                x = { path = "../../third-party/x", features = ["p"] }
                "#,
            ),
            (
                "two",
                r#"
                [target.'cfg(unix)'.dependencies]
                x = { path = "../../third-party/x", features = ["q"] }
                "#,
            ),
            (
                "three",
                r#"
                [dependencies]
                x = { path = "../../third-party/x" }
                "#,
            ),
        ],
    );
    let graph = workspace.graph();
    let mut builder = shared_triple_builder(&graph, &[None]);
    builder.set_resolver(CargoResolverVersion::V1);
    let hakari = builder.compute();
    assert_eq!(
        OutputSection::all(&hakari),
        [OutputSection {
            triple: Some(SHARED_TRIPLE),
            build_platform: BuildPlatform::Target,
            packages: BTreeMap::from([("x", BTreeSet::from(["p", "q"]))]),
        }],
    );
    workspace.assert_verifies(&[None], &hakari);
}
