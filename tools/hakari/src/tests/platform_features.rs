// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use super::helpers::{OutputSection, SHARED_TRIPLE, TempWorkspace, shared_triple_builder};
use guppy::graph::cargo::{BuildPlatform, CargoResolverVersion};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn platform_specific_feature_kept_in_top_level_section() {
    // `one` builds `x` without any features, and `two` builds it with `q` and
    // `y`. `q` only turns on `y` on Windows, so hakari must list both.
    //
    // `y` turns on `z` on every platform, so `z` doesn't need to be listed.
    let workspace = platform_specific_feature_workspace("cfg(windows)", None);
    for flags in [&[][..], &[None]] {
        workspace.assert_output_verifies(
            flags,
            &[OutputSection {
                triple: None,
                build_platform: BuildPlatform::Target,
                packages: BTreeMap::from([
                    ("unified", BTreeSet::from(["p"])),
                    ("x", BTreeSet::from(["q", "y"])),
                ]),
            }],
        );
    }
}

#[test]
fn platform_specific_feature_in_target_section() {
    // This is like `platform_specific_feature_kept_in_top_level_section`,
    // except `one` and `two` only depend on `x` on Unix, so `x` goes in the
    // Linux section.
    let q = BTreeSet::from(["q"]);
    let q_y = BTreeSet::from(["q", "y"]);
    let cases = [
        // `q` turns on `y` on Linux, so `y` doesn't need to be listed.
        ("cfg(unix)", &[None][..], &q),
        // `q` doesn't turn on `y` on Linux.
        ("cfg(windows)", &[None], &q_y),
        // Hakari doesn't know whether AVX2 is available, so `q` might not turn
        // on `y`.
        (r#"cfg(target_feature = "avx2")"#, &[None], &q_y),
        // `q` turns on `y` without `my_flag`, but not with it.
        ("cfg(not(my_flag))", &[None], &q),
        ("cfg(not(my_flag))", &[Some("my_flag")], &q_y),
        // The section applies to builds both with and without `my_flag`.
        ("cfg(not(my_flag))", &[None, Some("my_flag")], &q_y),
    ];
    for (y_target, flags, x_features) in cases {
        eprintln!("y is under {y_target}, platform flags are {flags:?}");
        platform_specific_feature_workspace(y_target, Some("cfg(unix)")).assert_output_verifies(
            flags,
            &[
                OutputSection {
                    triple: None,
                    build_platform: BuildPlatform::Target,
                    packages: BTreeMap::from([("unified", BTreeSet::from(["p"]))]),
                },
                OutputSection {
                    triple: Some(SHARED_TRIPLE),
                    build_platform: BuildPlatform::Target,
                    packages: BTreeMap::from([("x", x_features.clone())]),
                },
            ],
        );
    }
}

#[test]
fn platform_specific_feature_with_resolver_1() {
    // Version 1 of the resolver turns on `y` through `q` on every platform, even
    // though `x` only depends on `y` on Windows.
    let workspace = platform_specific_feature_workspace("cfg(windows)", None);
    let graph = workspace.graph();
    let mut builder = shared_triple_builder(&graph, &[None]);
    builder.set_resolver(CargoResolverVersion::V1);
    assert_eq!(
        OutputSection::all(&builder.compute()),
        [OutputSection {
            triple: None,
            build_platform: BuildPlatform::Target,
            packages: BTreeMap::from([
                ("unified", BTreeSet::from(["p"])),
                ("x", BTreeSet::from(["q"])),
            ]),
        }],
    );
}

#[test]
fn platform_specific_feature_cycle() {
    // `a` always turns on `b`, but `b` only turns on `a` on Windows. Hakari
    // lists every feature in a cycle, even if part of the cycle is
    // platform-specific.
    let workspace = TempWorkspace::new(
        &[
            (
                "x",
                r#"
                [features]
                a = ["b", "dep:a"]
                b = ["a/r"]

                [target.'cfg(windows)'.dependencies]
                a = { path = "../a", optional = true }
                "#,
            ),
            (
                "a",
                r#"
                [features]
                r = []
                "#,
            ),
        ],
        &[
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
                x = { path = "../../third-party/x", features = ["a"] }
                "#,
            ),
        ],
    );
    workspace.assert_output_verifies(
        &[None],
        &[OutputSection {
            triple: None,
            build_platform: BuildPlatform::Target,
            packages: BTreeMap::from([("x", BTreeSet::from(["a", "b"]))]),
        }],
    );
}

/// Creates a workspace where `x`'s `q` feature turns on its `y` feature, but
/// only on platforms that match `y_target`.
///
/// `one` builds `x` without any features, and `two` builds it with `q` and
/// `y`. Both of them only build `x` on platforms that match `x_target`, if it
/// is provided.
///
/// `one` and `two` also build `unified` with different features on every
/// platform, so that the output always has a top-level section.
fn platform_specific_feature_workspace(y_target: &str, x_target: Option<&str>) -> TempWorkspace {
    let x_manifest = format!(
        r#"
        [features]
        q = ["y/r"]
        y = ["dep:y", "z"]
        z = []

        [target.'{y_target}'.dependencies]
        y = {{ path = "../y", optional = true }}
        "#
    );
    let x_section = match x_target {
        Some(x_target) => format!("[target.'{x_target}'.dependencies]"),
        None => "[dependencies]".to_owned(),
    };
    let [one, two] =
        [("[]", "[]"), (r#"["p"]"#, r#"["q", "y"]"#)].map(|(unified_features, x_features)| {
            format!(
                r#"
                [dependencies.unified]
                path = "../../third-party/unified"
                features = {unified_features}

                {x_section}
                x = {{ path = "../../third-party/x", features = {x_features} }}
                "#
            )
        });
    TempWorkspace::new(
        &[
            ("unified", "[features]\np = []\n"),
            ("x", &x_manifest),
            ("y", "[features]\nr = []\n"),
        ],
        &[("one", &one), ("two", &two)],
    )
}
