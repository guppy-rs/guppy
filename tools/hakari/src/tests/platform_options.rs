// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use super::helpers::{
    OutputSection, SHARED_TRIPLE, TempWorkspace, reverse_dep_builder, shared_triple_builder,
    shared_triple_platform,
};
use crate::{PlatformError, internals::OutputPlatform};
use guppy::{
    errors::CfgErrorKind,
    graph::cargo::BuildPlatform,
    platform::{Platform, TargetFeatures},
};
use std::collections::{BTreeMap, BTreeSet};

#[test]
fn platform_options_select_dependencies() {
    // `one` depends on each third-party crate without `p`, and `two`
    // depends on it with `p`. So hakari adds every crate that's built to
    // the output:
    //
    // * `always` is built on every platform, so it's in the top-level
    //   section.
    // * `flag` and `key-value` are only built if the platform has a
    //   matching flag.
    // * `avx2` is only built if the `avx2` target feature is on, and
    //   `not-avx2` is only built if it's off. If the target features are
    //   unknown, either one could be built, so hakari adds both.
    //
    // Each case lists the crates that should be in the platform's section,
    // so `always` isn't in any of them.
    let third_party = ["always", "flag", "key-value", "avx2", "not-avx2"].map(|name| {
        (
            name,
            r#"
            [features]
            p = []
            "#,
        )
    });
    let workspace = TempWorkspace::new(
        &third_party,
        &[
            (
                "one",
                r#"
                [dependencies]
                always = { path = "../../third-party/always" }

                [target.'cfg(my_flag)'.dependencies]
                flag = { path = "../../third-party/flag" }

                [target.'cfg(my_key = "value")'.dependencies]
                key-value = { path = "../../third-party/key-value" }

                [target.'cfg(target_feature = "avx2")'.dependencies]
                avx2 = { path = "../../third-party/avx2" }

                [target.'cfg(not(target_feature = "avx2"))'.dependencies]
                not-avx2 = { path = "../../third-party/not-avx2" }
                "#,
            ),
            (
                "two",
                r#"
                [dependencies]
                always = { path = "../../third-party/always", features = ["p"] }

                [target.'cfg(my_flag)'.dependencies]
                flag = { path = "../../third-party/flag", features = ["p"] }

                [target.'cfg(my_key = "value")'.dependencies]
                key-value = { path = "../../third-party/key-value", features = ["p"] }

                [target.'cfg(target_feature = "avx2")'.dependencies]
                avx2 = { path = "../../third-party/avx2", features = ["p"] }

                [target.'cfg(not(target_feature = "avx2"))'.dependencies]
                not-avx2 = { path = "../../third-party/not-avx2", features = ["p"] }
                "#,
            ),
        ],
    );
    let graph = workspace.graph();

    let cases: [(TargetFeatures, Option<&str>, &[&str]); 8] = [
        (TargetFeatures::Unknown, None, &["avx2", "not-avx2"]),
        (
            TargetFeatures::Unknown,
            Some("my_flag"),
            &["avx2", "flag", "not-avx2"],
        ),
        (
            TargetFeatures::Unknown,
            Some("my_key=\"value\""),
            &["avx2", "key-value", "not-avx2"],
        ),
        (
            TargetFeatures::Unknown,
            Some("my_key=\"other\""),
            &["avx2", "not-avx2"],
        ),
        (
            TargetFeatures::Unknown,
            Some("other_flag"),
            &["avx2", "not-avx2"],
        ),
        (TargetFeatures::All, None, &["avx2"]),
        (TargetFeatures::features(["avx2"]), None, &["avx2"]),
        (TargetFeatures::features(["sse2"]), None, &["not-avx2"]),
    ];
    for (target_features, flag, expected) in cases {
        let platform = shared_triple_platform(target_features, flag);
        let mut builder = shared_triple_builder(&graph, &[]);
        builder
            .set_platforms([platform.clone()])
            .expect("platform is valid");
        let hakari = builder.compute();

        let platform_specific: BTreeSet<_> = hakari
            .output_map
            .iter()
            .filter(|(key, _)| key.platform != OutputPlatform::Always)
            .flat_map(|(_, packages)| packages.values())
            .map(|(package, _)| package.name())
            .collect();
        assert_eq!(
            platform_specific,
            expected.iter().copied().collect(),
            "for platform {platform:?}",
        );
    }
}

#[test]
fn second_platform_covers_host_without_flags() {
    // With `--target`, Cargo builds proc macros without `my_flag`. There,
    // `mac-one` builds `x` with `p`, and `mac-two` builds it without `p`.
    //
    // Hakari only finds this if the platform is also listed without
    // `my_flag`.
    let workspace = TempWorkspace::new(
        &[(
            "x",
            r#"
            [features]
            p = []
            "#,
        )],
        &[
            (
                "mac-one",
                r#"
                [lib]
                proc-macro = true

                [dependencies]
                x = { path = "../../third-party/x" }

                [target.'cfg(not(my_flag))'.dependencies]
                x = { path = "../../third-party/x", features = ["p"] }
                "#,
            ),
            (
                "mac-two",
                r#"
                [lib]
                proc-macro = true

                [dependencies]
                x = { path = "../../third-party/x" }
                "#,
            ),
        ],
    );
    workspace.assert_output_verifies(&[Some("my_flag")], &[]);
    workspace.assert_output_verifies(
        &[Some("my_flag"), None],
        &[OutputSection {
            triple: Some(SHARED_TRIPLE),
            build_platform: BuildPlatform::Host,
            packages: BTreeMap::from([("x", BTreeSet::from(["p"]))]),
        }],
    );
}

#[test]
fn debug_assertions_select_dependencies() {
    // `one` depends on `x` without `p`, and `two` depends on it with `p`.
    // Both dependencies only apply if debug assertions are off. So hakari
    // adds `x` with `p` if they're off, and nothing if they're on.
    let workspace = TempWorkspace::new(
        &[(
            "x",
            r#"
            [features]
            p = []
            "#,
        )],
        &[
            (
                "one",
                r#"
                [target.'cfg(not(debug_assertions))'.dependencies]
                x = { path = "../../third-party/x" }
                "#,
            ),
            (
                "two",
                r#"
                [target.'cfg(not(debug_assertions))'.dependencies]
                x = { path = "../../third-party/x", features = ["p"] }
                "#,
            ),
        ],
    );
    let graph = workspace.graph();
    let x_with_p = OutputSection {
        triple: Some(SHARED_TRIPLE),
        build_platform: BuildPlatform::Target,
        packages: BTreeMap::from([("x", BTreeSet::from(["p"]))]),
    };
    for (debug_assertions, expected) in [(true, vec![]), (false, vec![x_with_p])] {
        let mut platform = shared_triple_platform(TargetFeatures::Unknown, None);
        platform.set_debug_assertions(debug_assertions);
        let mut builder = shared_triple_builder(&graph, &[]);
        builder
            .set_platforms([platform])
            .expect("platform is valid");
        assert_eq!(
            OutputSection::all(&builder.compute()),
            expected,
            "with debug assertions set to {debug_assertions}",
        );
    }
}

#[test]
fn invalid_platforms_are_rejected() {
    let mut builder = reverse_dep_builder();
    let original =
        Platform::new("aarch64-apple-darwin", TargetFeatures::Unknown).expect("triple is known");
    builder
        .set_platforms([original.clone()])
        .expect("platform is valid");
    let valid = Platform::new(SHARED_TRIPLE, TargetFeatures::Unknown).expect("triple is known");

    let mut invalid_flag = valid.clone();
    #[expect(deprecated)]
    invalid_flag.add_flags(["unix"]);
    let error = builder
        .set_platforms([valid.clone(), invalid_flag])
        .expect_err("a flag that can't match is rejected");
    assert_eq!(
        error,
        PlatformError::InvalidFlag {
            triple: SHARED_TRIPLE.to_owned(),
            flag: "unix".to_owned(),
            kind: CfgErrorKind::Builtin,
        },
    );

    let invalid_feature =
        Platform::new(SHARED_TRIPLE, TargetFeatures::features(["+sse2"])).expect("triple is known");
    let error = builder
        .set_platforms([valid.clone(), invalid_feature])
        .expect_err("a target feature that can't match is rejected");
    assert_eq!(
        error,
        PlatformError::InvalidTargetFeature {
            triple: SHARED_TRIPLE.to_owned(),
            feature: "+sse2".to_owned(),
        },
    );

    let custom = Platform::new_custom_cfg(
        "my-target",
        "panic=\"unwind\"\ntarget_arch=\"x86_64\"\ntarget_endian=\"little\"\n\
         target_os=\"linux\"\ntarget_pointer_width=\"64\"\n",
        TargetFeatures::Unknown,
    )
    .expect("custom platform is valid");
    let error = builder
        .set_platforms([valid, custom])
        .expect_err("a custom platform is rejected");
    assert_eq!(
        error,
        PlatformError::CustomPlatform {
            triple: "my-target".to_owned(),
        },
    );

    let platforms: Vec<_> = builder.platforms().collect();
    assert_eq!(
        platforms,
        [&original],
        "the builder is unchanged after an error"
    );
}
