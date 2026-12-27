// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use super::helpers::{OutputSection, SHARED_TRIPLE, TempWorkspace, shared_triple_builder};
use crate::UnifyTargetHost;
use guppy::graph::cargo::{BuildPlatform, CargoResolverVersion};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn target_and_host_can_differ_without_unification() {
    // With version 2 of the resolver and `UnifyTargetHost::None`, hakari
    // looks at the target and the host separately, and only adds a line if
    // a package is built in more than one way for one of them.
    //
    // `one` uses the proc macro `mac-one`, and `two` uses `mac-two`. The
    // dependencies of proc macros are built for the host.
    //
    // * `x` is built with `p` for the target, and with `q` for the host.
    //   That's allowed, so `x` isn't in the output.
    // * `y` is built both with and without `p` for the target, but only
    //   with `q` for the host. So hakari only adds it to `[dependencies]`.
    // * `z` is built both with and without `q` for the host, but only with
    //   `p` for the target. So hakari only adds it to
    //   `[build-dependencies]`.
    let workspace = TempWorkspace::new(
        &[
            (
                "mac-one",
                r#"
                [lib]
                proc-macro = true

                [dependencies]
                x = { path = "../x", features = ["q"] }
                y = { path = "../y", features = ["q"] }
                z = { path = "../z", features = ["q"] }
                "#,
            ),
            (
                "mac-two",
                r#"
                [lib]
                proc-macro = true

                [dependencies]
                z = { path = "../z" }
                "#,
            ),
            ("x", "[features]\np = []\nq = []\n"),
            ("y", "[features]\np = []\nq = []\n"),
            ("z", "[features]\np = []\nq = []\n"),
        ],
        &[
            (
                "one",
                r#"
                [dependencies]
                mac-one = { path = "../../third-party/mac-one" }
                x = { path = "../../third-party/x", features = ["p"] }
                y = { path = "../../third-party/y", features = ["p"] }
                z = { path = "../../third-party/z", features = ["p"] }
                "#,
            ),
            (
                "two",
                r#"
                [dependencies]
                mac-two = { path = "../../third-party/mac-two" }
                y = { path = "../../third-party/y" }
                "#,
            ),
        ],
    );
    let graph = workspace.graph();
    let mut builder = shared_triple_builder(&graph, &[None]);
    builder.set_unify_target_host(UnifyTargetHost::None);
    let section = |build_platform, packages: &[(&'static str, &'static str)]| OutputSection {
        triple: None,
        build_platform,
        packages: packages
            .iter()
            .map(|&(name, feature)| (name, BTreeSet::from([feature])))
            .collect(),
    };

    let hakari = builder.clone().compute();
    assert_eq!(
        OutputSection::all(&hakari),
        [
            section(BuildPlatform::Target, &[("y", "p")]),
            section(BuildPlatform::Host, &[("z", "q")]),
        ],
    );
    workspace.assert_verifies(&[None], &hakari);

    // `output_single_feature` also adds packages that are only built in one
    // way, so both sections list all of `x`, `y` and `z`. `[dependencies]`
    // still only gets `p`, and `[build-dependencies]` only gets `q`.
    builder.set_output_single_feature(true);
    let hakari = builder.compute();
    let sections = OutputSection::all(&hakari)
        .into_iter()
        .map(|section| {
            let packages =
                ["x", "y", "z"].map(|name| section.packages.get(name).cloned().unwrap_or_default());
            (section.build_platform, packages)
        })
        .collect::<Vec<_>>();
    assert_eq!(
        sections,
        [
            (
                BuildPlatform::Target,
                ["p", "p", "p"].map(|f| BTreeSet::from([f]))
            ),
            (
                BuildPlatform::Host,
                ["q", "q", "q"].map(|f| BTreeSet::from([f]))
            ),
        ],
    );
}

#[test]
fn target_and_host_lines_both_needed_with_resolver_1() {
    // With version 1 of the resolver, `x` needs a line for the target and
    // one for the host, even with `UnifyTargetHost::None`. That's because
    // version 1 turns on the same features for both.
    //
    // In the first case below, `x` is built with and without `p` for the
    // target, but only with `q` for the host. With only a `p` line in
    // `[dependencies]`, `one` would build `x` with `p` and `q` (its proc
    // macro asks for `q`), but `two` and `three` would build it with only
    // `p`. A `q` line in `[build-dependencies]` turns on `q` for all three.
    //
    // The second case is the same, with the target and host swapped.
    let macros = [
        (
            "mac-plain",
            "[lib]\nproc-macro = true\n[dependencies]\nx = { path = \"../x\" }\n",
        ),
        (
            "mac-q",
            "[lib]\nproc-macro = true\n[dependencies]\n\
             x = { path = \"../x\", features = [\"q\"] }\n",
        ),
        (
            "mac-p",
            "[lib]\nproc-macro = true\n[dependencies]\n\
             x = { path = \"../x\", features = [\"p\"] }\n",
        ),
        ("x", "[features]\np = []\nq = []\n"),
    ];
    let mac = |name| format!("[dependencies.{name}]\npath = \"../../third-party/{name}\"\n");
    let x = |features| {
        format!("[dependencies.x]\npath = \"../../third-party/x\"\nfeatures = {features}\n")
    };
    let cases = [
        (
            "two ways for the target",
            [mac("mac-q"), x("[\"p\"]"), x("[]")],
            ["p", "q"],
        ),
        (
            "two ways for the host",
            [x("[\"q\"]"), mac("mac-p"), mac("mac-plain")],
            ["q", "p"],
        ),
    ];
    for (description, [one, two, three], [target_feature, host_feature]) in cases {
        let workspace =
            TempWorkspace::new(&macros, &[("one", &one), ("two", &two), ("three", &three)]);
        let graph = workspace.graph();
        for resolver in [CargoResolverVersion::V1, CargoResolverVersion::V1Install] {
            let mut builder = shared_triple_builder(&graph, &[None]);
            builder
                .set_resolver(resolver)
                .set_unify_target_host(UnifyTargetHost::None);
            let hakari = builder.compute();
            assert_eq!(
                OutputSection::all(&hakari),
                [
                    (BuildPlatform::Target, target_feature),
                    (BuildPlatform::Host, host_feature),
                ]
                .map(|(build_platform, feature)| OutputSection {
                    triple: None,
                    build_platform,
                    packages: BTreeMap::from([("x", BTreeSet::from([feature]))]),
                }),
                "{description}, with resolver {resolver:?}",
            );
            workspace.assert_verifies(&[None], &hakari);
        }
    }
}

#[test]
fn verify_error_if_target_and_host_differ() {
    // Verification should fail, and only report `x`.
    //
    // * `x` is built with `p` for the target, because `one` asks for it,
    //   and without `p` for the host, as a dependency of the proc macro
    //   `mac`. That's an error, even though the target and the host each
    //   build `x` in only one way.
    // * `one` builds `excluded` with `y`, and `two` builds it without `y`.
    //   But `excluded` is a final exclude, so that isn't an error.
    // * `mac` is only built in one way, so it isn't an error. The test also
    //   turns on `output_single_feature`, which makes hakari list such
    //   packages in the generated output. Verification still mustn't report
    //   them.
    let workspace = TempWorkspace::new(
        &[
            (
                "excluded",
                r#"
                [features]
                y = []
                "#,
            ),
            (
                "mac",
                r#"
                [lib]
                proc-macro = true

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
                mac = { path = "../../third-party/mac" }
                x = { path = "../../third-party/x", features = ["p"] }
                "#,
            ),
            (
                "two",
                r#"
                [dependencies]
                excluded = { path = "../../third-party/excluded" }
                "#,
            ),
        ],
    );
    let graph = workspace.graph();
    let find = |name| {
        graph
            .packages()
            .find(|package| package.name() == name)
            .expect("package is in the graph")
            .id()
    };
    for output_single_feature in [false, true] {
        let mut builder = shared_triple_builder(&graph, &[None]);
        builder
            .set_output_single_feature(output_single_feature)
            .add_final_excludes([find("excluded")])
            .expect("excluded is known to the graph");
        let errs = builder.verify().expect_err("x is built in two ways");
        assert_eq!(
            errs.dependency_ids,
            BTreeSet::from([find("x")]),
            "with output_single_feature set to {output_single_feature}",
        );
    }
}

#[test]
fn target_and_host_lines_simulated_in_one_build() {
    // Hakari shouldn't add `quote`.
    //
    // * `one` builds `th` with `y`, and `two` builds it without `y`, so
    //   hakari adds `th` with `y` to the workspace-hack's `[dependencies]`.
    // * `th` depends on the proc macro `mac`, which depends on `syn`
    //   without `full`. `one` also lists `syn` with `full` as a build
    //   dependency, and `two` doesn't. So on the host, `one` builds `syn`
    //   with `full` and `two` builds it without, and hakari adds `syn` with
    //   `full` to `[build-dependencies]`.
    // * `quote` is always built with `p`, because `mac` asks for it.
    //
    // The workspace-hack's `syn` line by itself builds `quote` without `p`.
    // But Cargo builds that line together with the `th` line, which turns
    // on `p` through `mac`. `simulate` resolves the two sections one at a
    // time, so it has to combine the two results before hakari looks for
    // feature sets that no member's build has. Otherwise, hakari would find
    // `quote` without `p`, and add `quote`.
    let workspace = TempWorkspace::new(
        &[
            (
                "mac",
                r#"
                [lib]
                proc-macro = true

                [dependencies]
                quote = { path = "../quote", features = ["p"] }
                syn = { path = "../syn" }
                "#,
            ),
            (
                "quote",
                r#"
                [features]
                p = []
                "#,
            ),
            (
                "syn",
                r#"
                [features]
                full = []

                [dependencies]
                quote = { path = "../quote" }
                "#,
            ),
            (
                "th",
                r#"
                [features]
                y = []

                [dependencies]
                mac = { path = "../mac" }
                "#,
            ),
        ],
        &[
            (
                "one",
                r#"
                [dependencies]
                th = { path = "../../third-party/th", features = ["y"] }

                [build-dependencies]
                syn = { path = "../../third-party/syn", features = ["full"] }
                "#,
            ),
            (
                "two",
                r#"
                [dependencies]
                th = { path = "../../third-party/th" }
                "#,
            ),
        ],
    );
    workspace.assert_output_verifies(
        &[None],
        &[
            OutputSection {
                triple: None,
                build_platform: BuildPlatform::Target,
                packages: BTreeMap::from([("th", BTreeSet::from(["y"]))]),
            },
            OutputSection {
                triple: None,
                build_platform: BuildPlatform::Host,
                packages: BTreeMap::from([("syn", BTreeSet::from(["full"]))]),
            },
        ],
    );
}

#[test]
fn target_and_host_lines_simulated_together() {
    // `mac` is a proc macro, so it's always built on the host.
    //
    // * On platforms that aren't Unix:
    //   * `one` builds `mac` with `q`, and `two` builds it without `q`, so
    //     hakari adds `mac` with `q` to the host's top-level section.
    //   * `one` builds `leaf` without `y`, and `two` builds it with `y`, so
    //     hakari adds `leaf` with `y` to the target's top-level section.
    // * On Linux:
    //   * `mac` is always built with `q` and `r`, because `leaf` asks for
    //     them.
    //
    // On Linux, the top-level sections build `mac` with:
    //
    // * `q` and `r`, because the target's section has `leaf`.
    // * `q`, because the host's section has it.
    //
    // Cargo builds both sections at once, so `mac` is only built with `q` and
    // `r`. So `mac` doesn't need to be in the Linux section. Hakari would
    // only add it if it looked at the target and host sections separately.
    let workspace = TempWorkspace::new(
        &[
            (
                "leaf",
                r#"
                [features]
                y = []

                [dependencies]
                mac = { path = "../mac" }

                [target.'cfg(unix)'.dependencies]
                mac = { path = "../mac", features = ["q", "r"] }
                "#,
            ),
            (
                "mac",
                r#"
                [lib]
                proc-macro = true

                [features]
                q = []
                r = []
                "#,
            ),
        ],
        &[
            (
                "one",
                r#"
                [dependencies]
                leaf = { path = "../../third-party/leaf" }

                [build-dependencies]
                mac = { path = "../../third-party/mac", features = ["q"] }
                "#,
            ),
            (
                "two",
                r#"
                [dependencies]
                leaf = { path = "../../third-party/leaf", features = ["y"] }
                "#,
            ),
        ],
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
                triple: None,
                build_platform: BuildPlatform::Host,
                packages: BTreeMap::from([("mac", BTreeSet::from(["q"]))]),
            },
        ],
    );
}

#[test]
fn target_and_host_lines_resolved_separately() {
    // This shows a known bug in hakari, where it adds a line that isn't needed.
    // For more about the bug, see `ComputedMapBuild::simulate`.
    //
    // * On platforms that aren't Unix:
    //   * `one` builds `on-target` and `on-host` with `y`, and `two` builds them
    //     without `y`, so hakari adds both of them with `y` to the top-level
    //     sections: `on-target` for the target, and `on-host` for the host.
    // * On Linux:
    //   * `on-target` and `on-host` are always built with `y`.
    //   * `x` is always built on the host with `p` and `q`, because `on-target`
    //     asks for `p` and `on-host` asks for `q`.
    //   * `leaf` is always built on the host with `r`, because `p` turns on
    //     `leaf`, and `q` turns on its `r` feature.
    //
    // With the top-level sections, Cargo builds `leaf` the same way on Linux. So
    // `leaf` doesn't need to be in the output.
    //
    // The bug is that hakari resolves the target and host sections separately:
    //
    // * The target's section turns on `x` with `p`, so `leaf` is built without
    //   `r`.
    // * The host's section turns on `x` with `q`, so `leaf` isn't built at all.
    //
    // In neither case is `leaf` built with `r`, so hakari adds `leaf` with `r`
    // to the Linux section. This line is redundant but harmless. Once the bug
    // is fixed, the output should no longer have it.
    let workspace = TempWorkspace::new(
        &[
            (
                "leaf",
                r#"
                [features]
                r = []
                "#,
            ),
            (
                "on-host",
                r#"
                [features]
                y = []

                [target.'cfg(unix)'.dependencies]
                x = { path = "../x", features = ["q"] }
                "#,
            ),
            (
                "on-target",
                r#"
                [features]
                y = []

                [target.'cfg(unix)'.build-dependencies]
                x = { path = "../x", features = ["p"] }
                "#,
            ),
            (
                "x",
                r#"
                [features]
                p = ["dep:leaf"]
                q = ["leaf?/r"]

                [dependencies]
                leaf = { path = "../leaf", optional = true }
                "#,
            ),
        ],
        &[
            (
                "one",
                r#"
                [dependencies]
                on-target = { path = "../../third-party/on-target", features = ["y"] }

                [build-dependencies]
                on-host = { path = "../../third-party/on-host", features = ["y"] }
                "#,
            ),
            (
                "two",
                r#"
                [dependencies]
                on-target = { path = "../../third-party/on-target" }

                [build-dependencies]
                on-host = { path = "../../third-party/on-host" }

                [target.'cfg(unix)'.dependencies]
                on-target = { path = "../../third-party/on-target", features = ["y"] }

                [target.'cfg(unix)'.build-dependencies]
                on-host = { path = "../../third-party/on-host", features = ["y"] }
                "#,
            ),
        ],
    );
    workspace.assert_output_verifies(
        &[None],
        &[
            OutputSection {
                triple: None,
                build_platform: BuildPlatform::Target,
                packages: BTreeMap::from([("on-target", BTreeSet::from(["y"]))]),
            },
            OutputSection {
                triple: None,
                build_platform: BuildPlatform::Host,
                packages: BTreeMap::from([("on-host", BTreeSet::from(["y"]))]),
            },
            OutputSection {
                triple: Some(SHARED_TRIPLE),
                build_platform: BuildPlatform::Host,
                packages: BTreeMap::from([("leaf", BTreeSet::from(["r"]))]),
            },
        ],
    );
}

/// Returns a workspace in which `t` is only built for the target, `h` is only
/// built for the host, and `both` is built for both. Each one is built with two
/// different sets of features.
fn target_host_and_both_workspace() -> TempWorkspace {
    TempWorkspace::new(
        &[
            (
                "mac-one",
                r#"
                [lib]
                proc-macro = true

                [dependencies]
                h = { path = "../h", features = ["q"] }
                both = { path = "../both", features = ["q", "r"] }
                "#,
            ),
            (
                "mac-two",
                r#"
                [lib]
                proc-macro = true

                [dependencies]
                h = { path = "../h" }
                "#,
            ),
            ("t", "[features]\np = []\n"),
            ("h", "[features]\nq = []\n"),
            ("both", "[features]\np = []\nq = []\nr = []\n"),
        ],
        &[
            (
                "one",
                r#"
                [dependencies]
                mac-one = { path = "../../third-party/mac-one" }
                t = { path = "../../third-party/t", features = ["p"] }
                both = { path = "../../third-party/both", features = ["p"] }
                "#,
            ),
            (
                "two",
                r#"
                [dependencies]
                mac-two = { path = "../../third-party/mac-two" }
                t = { path = "../../third-party/t" }
                "#,
            ),
        ],
    )
}

#[test]
fn unify_target_host_options() {
    let workspace = target_host_and_both_workspace();
    let graph = workspace.graph();
    let target = [("both", vec!["p", "q", "r"]), ("t", vec!["p"])];
    let host = [("both", vec!["p", "q", "r"]), ("h", vec!["q"])];
    let host_with_target = [
        ("both", vec!["p", "q", "r"]),
        ("h", vec!["q"]),
        ("t", vec!["p"]),
    ];
    let section = |build_platform, packages: &[(&'static str, Vec<&'static str>)]| OutputSection {
        triple: None,
        build_platform,
        packages: packages
            .iter()
            .map(|(name, features)| (*name, features.iter().copied().collect()))
            .collect(),
    };

    for (unify_target_host, expected_host) in [
        (UnifyTargetHost::UnifyIfBoth, &host[..]),
        // This also adds `t` to the host section. Neither option adds `h` to
        // the target section.
        (
            UnifyTargetHost::ReplicateTargetOnHost,
            &host_with_target[..],
        ),
    ] {
        let mut builder = shared_triple_builder(&graph, &[None]);
        builder.set_unify_target_host(unify_target_host);
        let hakari = builder.compute();
        assert_eq!(
            OutputSection::all(&hakari),
            [
                section(BuildPlatform::Target, &target),
                section(BuildPlatform::Host, expected_host),
            ],
            "for {unify_target_host:?}",
        );
        workspace.assert_verifies(&[None], &hakari);
    }
}

#[cfg(feature = "cli-support")]
#[test]
fn explain_lists_target_and_host_features() {
    let workspace = target_host_and_both_workspace();
    let graph = workspace.graph();
    let hakari = shared_triple_builder(&graph, &[None]).compute();
    let both_id = graph
        .packages()
        .find(|package| package.name() == "both")
        .expect("both is in the graph")
        .id();
    let explain = hakari.explain(both_id).expect("both is in the output");
    let output = explain.display().to_string();
    let headings: Vec<_> = output
        .lines()
        .filter(|line| line.contains("feature set"))
        .collect();
    assert_eq!(
        headings,
        [
            "on the target platform, feature set p was built by:",
            "on the host platform, feature set q, r was built by:",
        ],
        "full output:\n{output}",
    );
}
