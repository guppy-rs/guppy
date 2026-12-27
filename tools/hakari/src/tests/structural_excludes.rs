// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use super::helpers::reverse_dep_builder;
use crate::{
    Hakari, HakariBuilder,
    internals::{OutputKey, OutputPlatform},
};
use fixtures::json::{
    JsonFixture, METADATA_HAKARI_REVERSE_DEP_BUILD_ON_HACK,
    METADATA_HAKARI_REVERSE_DEP_CFG_ON_HACK, METADATA_HAKARI_REVERSE_DEP_LEAF,
    METADATA_HAKARI_REVERSE_DEP_MEMBER_DEV, METADATA_HAKARI_REVERSE_DEP_MEMBER_UNLINKED,
    METADATA_HAKARI_REVERSE_DEP_NORMAL_ON_HACK, METADATA_HAKARI_REVERSE_DEP_VIA_MEMBER_DEV,
    METADATA_HAKARI_REVERSE_DEP_VIA_MEMBER_PUBLISHED,
    METADATA_HAKARI_REVERSE_DEP_VIA_MEMBER_UNLINKED,
    METADATA_HAKARI_REVERSE_DEP_VIA_NORMAL_ON_HACK,
};
use guppy::{
    PackageId,
    graph::{PackageGraph, cargo::BuildPlatform},
};
use std::collections::BTreeSet;

fn section_ids<'g>(hakari: &Hakari<'g>, output_key: OutputKey) -> BTreeSet<&'g PackageId> {
    hakari
        .output_map
        .range_by(|key| key.0.cmp(&output_key))
        .map(|dependency| dependency.package.id())
        .collect()
}

#[test]
fn fixpoint_never_adds_workspace_packages() {
    // This fixture has third-party-to-member edges:
    //
    // * hrd-via-member-dev -> hrd-member-dev
    // * hrd-via-member-unlinked -> hrd-member-unlinked
    // * hrd-via-member-published -> hrd-member-published
    //
    // so the fixpoint loop reaches workspace members.
    let mut builder = reverse_dep_builder();
    let graph = builder.graph();
    // The fixpoint loop only runs when this is false. (This is the default,
    // but let's be explicit anyway.)
    builder.set_output_single_feature(false);

    let member_dev_id = PackageId::new(METADATA_HAKARI_REVERSE_DEP_MEMBER_DEV);
    let member_unlinked_id = PackageId::new(METADATA_HAKARI_REVERSE_DEP_MEMBER_UNLINKED);
    builder
        .add_final_excludes([&member_dev_id, &member_unlinked_id])
        .expect("final excludes are known to the graph");
    let hakari = builder.compute();

    // Guard against the test becoming vacuous -- the fixpoint loop iterates
    // over the output feature sets, so ensure the corresponding packages
    // are present in the output map.
    let target_key = OutputKey {
        platform: OutputPlatform::Always,
        build_platform: BuildPlatform::Target,
    };
    let output_ids = section_ids(&hakari, target_key);
    for bridge_id in [
        METADATA_HAKARI_REVERSE_DEP_VIA_MEMBER_DEV,
        METADATA_HAKARI_REVERSE_DEP_VIA_MEMBER_UNLINKED,
    ] {
        assert!(
            output_ids.contains(&PackageId::new(bridge_id)),
            "{bridge_id} depends on a workspace member and is in the output \
             map, so the fixpoint loop reaches that member"
        );
    }

    for build in &hakari.computed_map {
        let input = build.input;
        let package = graph
            .metadata(build.package_id)
            .expect("package is in the graph");
        assert!(
            !package.in_workspace(),
            "the computed map only has third-party packages, but {} \
             is a workspace member (input platform: {input:?})",
            package.name()
        );
    }

    for dependency in &hakari.output_map {
        assert!(
            !dependency.package.in_workspace(),
            "the output map only has third-party packages, but {} \
             is a workspace member (output key: {:?})",
            dependency.package.name(),
            dependency.output_key,
        );
    }
}

#[test]
fn hakari_reverse_deps_not_unified() {
    let builder = reverse_dep_builder();
    let graph = builder.graph();
    let leaf_id = PackageId::new(METADATA_HAKARI_REVERSE_DEP_LEAF);
    let hakari = builder.compute();

    let expected_excludes = expected_structural_excludes();
    let structural_excludes: BTreeSet<PackageId> = hakari.structural_excludes().cloned().collect();
    assert_eq!(
        structural_excludes, expected_excludes,
        "structural excludes are exactly the third-party packages that would form a cycle"
    );
    for package_id in &expected_excludes {
        assert!(
            hakari
                .is_structural_excluded(package_id)
                .expect("package ID is known"),
            "{package_id} is structurally excluded"
        );
    }
    assert!(
        !hakari
            .is_structural_excluded(&leaf_id)
            .expect("package ID is known"),
        "{leaf_id} is not structurally excluded"
    );
    for package in graph.workspace().iter() {
        assert!(
            !hakari
                .is_structural_excluded(package.id())
                .expect("package ID is known"),
            "workspace package {} is not structurally excluded (workspace packages are \
             handled separately)",
            package.name()
        );
    }
    assert!(
        hakari
            .is_structural_excluded(&PackageId::new("unknown-package 0.1.0"))
            .is_err(),
        "unknown package IDs are an error"
    );

    let computed_ids: BTreeSet<&PackageId> = hakari
        .computed_map
        .iter()
        .map(|build| build.package_id)
        .collect();
    for package_id in &expected_excludes {
        assert!(
            !computed_ids.contains(package_id),
            "{package_id} is structurally excluded so it is never computed: {computed_ids:?}"
        );
    }
    for package in graph.workspace().iter() {
        assert!(
            !computed_ids.contains(package.id()),
            "workspace package {} is never computed",
            package.name()
        );
    }

    let target_key = OutputKey {
        platform: OutputPlatform::Always,
        build_platform: BuildPlatform::Target,
    };
    let host_key = OutputKey {
        platform: OutputPlatform::Always,
        build_platform: BuildPlatform::Host,
    };
    let output_keys: BTreeSet<OutputKey> = hakari
        .output_map
        .iter()
        .map(|dependency| dependency.output_key)
        .collect();
    assert_eq!(
        output_keys,
        [target_key, host_key].into_iter().collect(),
        "hrd-member-build's build-dependency on the hakari package makes \
         UnifyTargetHost::Auto resolve to replicate-target-on-host, so leaf's target \
         entry is replicated under the always/host key alongside always/target"
    );
    for key in [target_key, host_key] {
        let output_ids = section_ids(&hakari, key);
        let expected_ids: BTreeSet<&PackageId> = [&leaf_id].into_iter().collect();
        assert_eq!(
            output_ids, expected_ids,
            "[{key:?}] only leaf is unified: its features differ across workspace \
             members, and every other third-party package would form a cycle"
        );
        assert_eq!(
            hakari
                .output_map
                .get(&(key, &leaf_id))
                .expect("leaf is in the output map")
                .features,
            ["feat1", "feat2"].into_iter().collect::<BTreeSet<_>>(),
            "[{key:?}] leaf features unified"
        );
    }

    // The fixture's workspace-hack is up-to-date, so verify should pass.
    if let Err(errs) = hakari.builder().clone().verify() {
        panic!("verify failed for packages: {:?}", errs.dependency_ids);
    }
}

#[test]
fn unmanaged_members_are_not_cycle_roots() {
    let member_dev_id = PackageId::new(METADATA_HAKARI_REVERSE_DEP_MEMBER_DEV);
    let member_unlinked_id = PackageId::new(METADATA_HAKARI_REVERSE_DEP_MEMBER_UNLINKED);

    let mut final_excluded = reverse_dep_builder();
    final_excluded
        .add_final_excludes([&member_dev_id, &member_unlinked_id])
        .expect("final excludes are known to the graph");
    assert_unmanaged_members_unified(final_excluded, "final-excluded");

    let mut traversal_excluded = reverse_dep_builder();
    traversal_excluded
        .add_traversal_excludes([&member_dev_id, &member_unlinked_id])
        .expect("traversal excludes are known to the graph");
    assert_unmanaged_members_unified(traversal_excluded, "traversal-excluded");
}

fn assert_unmanaged_members_unified(builder: HakariBuilder<'_>, scenario: &str) {
    let via_member_published_id = PackageId::new(METADATA_HAKARI_REVERSE_DEP_VIA_MEMBER_PUBLISHED);
    let via_member_dev_id = PackageId::new(METADATA_HAKARI_REVERSE_DEP_VIA_MEMBER_DEV);
    let via_member_unlinked_id = PackageId::new(METADATA_HAKARI_REVERSE_DEP_VIA_MEMBER_UNLINKED);
    let leaf_id = PackageId::new(METADATA_HAKARI_REVERSE_DEP_LEAF);
    let hakari = builder.compute();

    // member-dev is no longer managed, and its only link to the hakari
    // package is a dev-dependency; member-unlinked is no longer managed
    // and has no link to the hakari package at all.
    for package_id in [&via_member_dev_id, &via_member_unlinked_id] {
        assert!(
            !hakari
                .is_structural_excluded(package_id)
                .expect("package ID is known"),
            "[{scenario}] {package_id} only reaches unmanaged members, so it is \
             not structurally excluded"
        );
    }
    // member-published is still managed, so via-member-published would
    // still form a cycle.
    assert!(
        hakari
            .is_structural_excluded(&via_member_published_id)
            .expect("package ID is known"),
        "[{scenario}] {via_member_published_id} reaches managed member hrd-member-published, so it \
         is structurally excluded"
    );

    let target_key = OutputKey {
        platform: OutputPlatform::Always,
        build_platform: BuildPlatform::Target,
    };
    let output_ids = section_ids(&hakari, target_key);
    let expected_ids: BTreeSet<&PackageId> =
        [&leaf_id, &via_member_dev_id, &via_member_unlinked_id]
            .into_iter()
            .collect();
    assert_eq!(
        output_ids, expected_ids,
        "[{scenario}] via-member-dev and via-member-unlinked are unified now that they can't \
         form a cycle"
    );
}

#[test]
fn hakari_reverse_deps_verify_failure() {
    let fixture = JsonFixture::metadata_hakari_reverse_dep();
    let hakari_id = fixture
        .details()
        .hakari_package()
        .expect("fixture declares a hakari package");

    // Make the fixture's workspace-hack stale by dropping the features it
    // requests from hrd-leaf. This will make verify fail for hrd-leaf.
    let leaf_dep_unified = r#""name":"hrd-leaf","source":null,"req":"*","kind":null,"rename":null,"optional":false,"uses_default_features":true,"features":["feat1","feat2"]"#;
    let leaf_dep_stale = leaf_dep_unified.replace(r#"["feat1","feat2"]"#, "[]");
    let json = fixture.json();
    assert_eq!(
        json.matches(leaf_dep_unified).count(),
        1,
        "hakari package's dependency on hrd-leaf occurs exactly once"
    );
    let stale_json = json.replace(leaf_dep_unified, &leaf_dep_stale);
    let graph = PackageGraph::from_json(stale_json).expect("stale fixture parsed");

    let builder = HakariBuilder::new(&graph, Some(hakari_id)).expect("builder created");
    let structural_excludes: BTreeSet<PackageId> = builder
        .clone()
        .compute()
        .structural_excludes()
        .cloned()
        .collect();
    let errs = builder
        .verify()
        .expect_err("stale hakari package fails verification");

    let leaf_id = PackageId::new(METADATA_HAKARI_REVERSE_DEP_LEAF);
    assert_eq!(
        errs.dependency_ids,
        [&leaf_id].into_iter().collect::<BTreeSet<_>>(),
        "only hrd-leaf is reported: the structurally excluded packages are \
         built with more than one feature set too, but verify skips them"
    );
    assert_eq!(
        structural_excludes,
        expected_structural_excludes(),
        "the cycle-forming packages really are structurally excluded here, so the check \
         above isn't tautological"
    );
}

// The third-party packages in the metadata_hakari_reverse_dep fixture that
// reach the hakari package or a managed member. See the fixture's
// definition for the graph and why each one counts.
fn expected_structural_excludes() -> BTreeSet<PackageId> {
    [
        METADATA_HAKARI_REVERSE_DEP_NORMAL_ON_HACK,
        METADATA_HAKARI_REVERSE_DEP_VIA_NORMAL_ON_HACK,
        METADATA_HAKARI_REVERSE_DEP_BUILD_ON_HACK,
        METADATA_HAKARI_REVERSE_DEP_CFG_ON_HACK,
        METADATA_HAKARI_REVERSE_DEP_VIA_MEMBER_PUBLISHED,
        METADATA_HAKARI_REVERSE_DEP_VIA_MEMBER_DEV,
        METADATA_HAKARI_REVERSE_DEP_VIA_MEMBER_UNLINKED,
    ]
    .into_iter()
    .map(PackageId::new)
    .collect()
}
