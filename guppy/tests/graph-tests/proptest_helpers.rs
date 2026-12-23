// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use fixtures::dep_helpers::{
    GraphAssert, GraphMetadata, GraphQuery, GraphSet, assert_induced_order, assert_link_order,
    assert_roots_in_topo_order,
};
use guppy::{
    DependencyKind, PackageId,
    graph::{
        DependencyDirection, PackageGraph, PackageLink, PackageMetadata, Prop010LinkVisitor,
        cargo::{BuildPlatform, CargoSet, InitialsPlatform},
        feature::{FeatureId, FeatureLabel, FeatureSet, StandardFeatures},
    },
    platform::EnabledTernary,
};
use pretty_assertions::assert_eq;
use proptest::{
    collection::{hash_set, vec},
    prelude::*,
    sample::Index,
};
use std::collections::{BTreeSet, HashSet};

macro_rules! proptest_suite {
    ($name: ident) => {
        mod $name {
            use crate::proptest_helpers::*;
            use fixtures::json::JsonFixture;

            // `to_summary_id` and `metadata_by_summary_id` live behind
            // the `summaries` feature; gate the roundtrip test on that
            // feature too, so this file compiles under `proptest1` alone.
            #[cfg(feature = "summaries")]
            #[test]
            fn proptest_summary_id_roundtrip() {
                run_summary_id_roundtrip(JsonFixture::$name().graph());
            }

            #[cfg(feature = "summaries")]
            #[test]
            fn proptest_features_only_summary_roundtrip() {
                run_features_only_summary_roundtrip(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_query_depends_on() {
                run_query_depends_on(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_feature_query_depends_on() {
                run_feature_query_depends_on(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_depends_on_same_package_id() {
                run_depends_on_same_package_id(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_depends_on_same_feature_id() {
                run_depends_on_same_feature_id(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_package_cycle_consistency() {
                run_package_cycle_consistency(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_feature_cycle_consistency() {
                run_feature_cycle_consistency(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_package_cycle_partition() {
                run_package_cycle_partition(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_feature_cycle_partition() {
                run_feature_cycle_partition(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_query_link_order() {
                run_query_link_order(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_query_roots() {
                run_query_roots(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_feature_query_roots() {
                run_feature_query_roots(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_query_induced_order() {
                run_query_induced_order(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_feature_query_induced_order() {
                run_feature_query_induced_order(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_subset_induced_order() {
                run_subset_induced_order(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_feature_subset_induced_order() {
                run_feature_subset_induced_order(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_resolve_contains() {
                run_resolve_contains(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_feature_resolve_contains() {
                run_feature_resolve_contains(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_resolve_ops() {
                run_resolve_ops(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_feature_resolve_ops() {
                run_feature_resolve_ops(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_package_feature_set_roundtrip() {
                run_package_feature_set_roundtrip(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_feature_set_props() {
                run_feature_set_props(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_query_starts_from() {
                run_query_starts_from(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_feature_query_starts_from() {
                run_feature_query_starts_from(JsonFixture::$name().graph());
            }

            #[test]
            fn proptest_cargo_set_dev_deps() {
                run_cargo_set_dev_deps(JsonFixture::$name().graph());
            }
        }
    };
}

// ---
// `run_*` proptest entry points.
//
// Each function owns one `proptest!` macro invocation; the per-fixture test
// functions generated by `proptest_suite!` just call into here. This keeps
// the heavy proptest macro expansion out of the per-fixture generated code
// and shrinks the integration-test binary's compile time substantially.
// ---

#[cfg(feature = "summaries")]
pub(super) fn run_summary_id_roundtrip(graph: &'static PackageGraph) {
    proptest!(|(package_id in graph.proptest1_id_strategy())| {
        let package = graph.metadata(package_id).expect("valid package ID");
        let summary_id = package.to_summary_id();
        let package2 = graph
            .metadata_by_summary_id(&summary_id)
            .expect("summary ID is valid");
        prop_assert_eq!(package_id, package2.id(), "roundtrip successful");
    })
}

#[cfg(feature = "summaries")]
pub(super) fn run_features_only_summary_roundtrip(graph: &'static PackageGraph) {
    use guppy::graph::{cargo::CargoSetInputs, summaries::CargoSetInputsSummary};

    let feature_graph = graph.feature_graph();

    proptest!(|(
        initial_ids in hash_set(graph.workspace().proptest1_id_strategy(), 0..8),
        initials_filter in prop::sample::select(StandardFeatures::VALUES.as_slice()),
        features_only in feature_graph.proptest1_set_strategy(),
        opts in graph.proptest1_cargo_options_strategy(),
    )| {
        let initials = graph
            .resolve_ids(initial_ids.iter().copied())
            .expect("valid package IDs")
            .to_feature_set(initials_filter);

        let inputs = CargoSetInputs::new(opts, features_only);
        let summary = CargoSetInputsSummary::new(&inputs).expect("inputs summary generated");
        let rebuilt = summary
            .to_cargo_set_inputs(graph)
            .expect("cargo set inputs rebuilt from the summary");

        prop_assert_eq!(
            &rebuilt.features_only,
            &inputs.features_only,
            "features-only set rebuilt from the summary"
        );

        let rebuilt_summary =
            CargoSetInputsSummary::new(&rebuilt).expect("inputs summary regenerated");
        prop_assert_eq!(
            &rebuilt_summary,
            &summary,
            "inputs summary regenerated from the rebuilt inputs"
        );

        let original_set = inputs
            .to_cargo_set(initials.clone())
            .expect("cargo set built from the original inputs");
        let rebuilt_set = rebuilt
            .to_cargo_set(initials)
            .expect("cargo set built from the rebuilt inputs");
        prop_assert_eq!(
            rebuilt_set.target_features(),
            original_set.target_features(),
            "target features match after the round trip"
        );
        prop_assert_eq!(
            rebuilt_set.host_features(),
            original_set.host_features(),
            "host features match after the round trip"
        );
    })
}

pub(super) fn run_query_depends_on(graph: &'static PackageGraph) {
    proptest!(|(
        ids in vec(graph.proptest1_id_strategy(), 1..16),
        query_direction in any::<DependencyDirection>(),
        iter_direction in any::<DependencyDirection>(),
        query_indexes in vec(any::<Index>(), 0..16),
    )| {
        depends_on(graph, &ids, query_direction, iter_direction, query_indexes, "query_depends_on");
    });
}

pub(super) fn run_feature_query_depends_on(package_graph: &'static PackageGraph) {
    let feature_graph = package_graph.feature_graph();
    proptest!(|(
        ids in vec(feature_graph.proptest1_id_strategy(), 1..16),
        query_direction in any::<DependencyDirection>(),
        iter_direction in any::<DependencyDirection>(),
        query_indexes in vec(any::<Index>(), 0..16),
    )| {
        depends_on(feature_graph, &ids, query_direction, iter_direction, query_indexes, "feature_query_depends_on");
    });
}

pub(super) fn run_depends_on_same_package_id(graph: &'static PackageGraph) {
    proptest!(|(query_id in graph.proptest1_id_strategy())| {
        depends_on_same_id(graph, query_id);
    });
}

pub(super) fn run_depends_on_same_feature_id(package_graph: &'static PackageGraph) {
    let feature_graph = package_graph.feature_graph();
    proptest!(|(query_id in feature_graph.proptest1_id_strategy())| {
        depends_on_same_id(feature_graph, query_id);
    });
}

pub(super) fn run_package_cycle_consistency(graph: &'static PackageGraph) {
    proptest!(|(query_id in graph.proptest1_id_strategy())| {
        cycle_consistency(graph, query_id);
    });
}

pub(super) fn run_feature_cycle_consistency(package_graph: &'static PackageGraph) {
    let feature_graph = package_graph.feature_graph();
    proptest!(|(query_id in feature_graph.proptest1_id_strategy())| {
        cycle_consistency(feature_graph, query_id);
    });
}

pub(super) fn run_package_cycle_partition(graph: &'static PackageGraph) {
    proptest!(|(
        a_id in graph.proptest1_id_strategy(),
        b_id in graph.proptest1_id_strategy(),
    )| {
        cycle_partition(graph, a_id, b_id);
    });
}

pub(super) fn run_feature_cycle_partition(package_graph: &'static PackageGraph) {
    let feature_graph = package_graph.feature_graph();
    proptest!(|(
        a_id in feature_graph.proptest1_id_strategy(),
        b_id in feature_graph.proptest1_id_strategy(),
    )| {
        cycle_partition(feature_graph, a_id, b_id);
    });
}

pub(super) fn run_query_link_order(graph: &'static PackageGraph) {
    proptest!(|(
        ids in vec(graph.proptest1_id_strategy(), 1..16),
        query_direction in any::<DependencyDirection>(),
        iter_direction in any::<DependencyDirection>(),
    )| {
        link_order(graph, &ids, query_direction, iter_direction, "query_link_order");
    });
}

pub(super) fn run_query_roots(graph: &'static PackageGraph) {
    proptest!(|(
        ids in vec(graph.proptest1_id_strategy(), 1..16),
        query_direction in any::<DependencyDirection>(),
        iter_direction in any::<DependencyDirection>(),
        query_indexes in vec((any::<Index>(), any::<Index>()), 0..128),
    )| {
        roots(graph, &ids, query_direction, iter_direction, query_indexes, "query_roots")?;
    });
}

pub(super) fn run_feature_query_roots(package_graph: &'static PackageGraph) {
    let feature_graph = package_graph.feature_graph();
    proptest!(|(
        ids in vec(feature_graph.proptest1_id_strategy(), 1..16),
        query_direction in any::<DependencyDirection>(),
        iter_direction in any::<DependencyDirection>(),
        query_indexes in vec((any::<Index>(), any::<Index>()), 0..128),
    )| {
        roots(feature_graph, &ids, query_direction, iter_direction, query_indexes, "feature_query_roots")?;
    });
}

pub(super) fn run_query_induced_order(graph: &'static PackageGraph) {
    proptest!(|(
        ids in vec(graph.proptest1_id_strategy(), 1..16),
        query_direction in any::<DependencyDirection>(),
    )| {
        let set = graph.resolve(&ids, query_direction);
        assert_induced_order(graph, &set, "query_induced_order");
    });
}

pub(super) fn run_feature_query_induced_order(package_graph: &'static PackageGraph) {
    let feature_graph = package_graph.feature_graph();
    proptest!(|(
        ids in vec(feature_graph.proptest1_id_strategy(), 1..16),
        query_direction in any::<DependencyDirection>(),
    )| {
        let set = feature_graph.resolve(&ids, query_direction);
        assert_induced_order(feature_graph, &set, "feature_query_induced_order");
    });
}

/// Checks sets that split a dependency cycle.
///
/// Only sets built directly from IDs can split a dependency cycle, since query
/// results always contain either all or none of a cycle. So this test builds
/// its sets from IDs directly, and biases its IDs towards cycle members.
pub(super) fn run_subset_induced_order(graph: &'static PackageGraph) {
    let cycle_members: Vec<_> = graph.all_cycles().into_iter().flatten().collect();

    proptest!(|(
        other_ids in vec(graph.proptest1_id_strategy(), 0..8),
        cycle_ids in prop::sample::subsequence(cycle_members.clone(), 0..=cycle_members.len()),
    )| {
        let ids: Vec<_> = other_ids.into_iter().chain(cycle_ids).collect();
        let set = graph.resolve_ids(ids.iter().copied()).expect("valid package IDs");
        assert_induced_order(graph, &set, "subset_induced_order");
        for direction in [DependencyDirection::Forward, DependencyDirection::Reverse] {
            assert_link_order(
                set.links(direction),
                set.root_ids(direction),
                direction,
                "subset_induced_order: link order",
            );
        }
    });
}

pub(super) fn run_feature_subset_induced_order(package_graph: &'static PackageGraph) {
    let feature_graph = package_graph.feature_graph();
    let cycle_members: Vec<_> = feature_graph.all_cycles().into_iter().flatten().collect();

    proptest!(|(
        other_ids in vec(feature_graph.proptest1_id_strategy(), 0..8),
        cycle_ids in prop::sample::subsequence(cycle_members.clone(), 0..=cycle_members.len()),
    )| {
        let ids: Vec<_> = other_ids.into_iter().chain(cycle_ids).collect();
        let set = feature_graph.resolve_ids(ids.iter().copied()).expect("valid feature IDs");
        assert_induced_order(feature_graph, &set, "feature_subset_induced_order");
    });
}

pub(super) fn run_resolve_contains(graph: &'static PackageGraph) {
    proptest!(|(
        query_ids in vec(graph.proptest1_id_strategy(), 1..16),
        direction in any::<DependencyDirection>(),
        test_ids in vec(graph.proptest1_id_strategy(), 0..64),
    )| {
        resolve_contains(graph, &query_ids, direction, &test_ids);
    });
}

pub(super) fn run_feature_resolve_contains(package_graph: &'static PackageGraph) {
    let feature_graph = package_graph.feature_graph();
    proptest!(|(
        query_ids in vec(feature_graph.proptest1_id_strategy(), 1..16),
        direction in any::<DependencyDirection>(),
        test_ids in vec(feature_graph.proptest1_id_strategy(), 0..64),
    )| {
        resolve_contains(feature_graph, &query_ids, direction, &test_ids);
    });
}

pub(super) fn run_resolve_ops(graph: &'static PackageGraph) {
    proptest!(|(
        resolve_tree in ResolveTree::strategy(graph.proptest1_id_strategy()),
    )| {
        resolve_ops(graph, resolve_tree);
    });
}

pub(super) fn run_feature_resolve_ops(package_graph: &'static PackageGraph) {
    let feature_graph = package_graph.feature_graph();
    proptest!(|(
        resolve_tree in ResolveTree::strategy(feature_graph.proptest1_id_strategy()),
    )| {
        resolve_ops(feature_graph, resolve_tree);
    });
}

pub(super) fn run_package_feature_set_roundtrip(package_graph: &'static PackageGraph) {
    let feature_graph = package_graph.feature_graph();
    proptest!(|(
        query_ids in vec(package_graph.proptest1_id_strategy(), 1..16),
        query_direction in any::<DependencyDirection>(),
        mut visitor in package_graph.proptest1_link_visitor_strategy(),
        test_ids in vec(feature_graph.proptest1_id_strategy(), 1..16),
        test_direction in any::<DependencyDirection>(),
    )| {
        visitor.check_depends_on(true);
        package_feature_set_roundtrip(
            package_graph,
            query_ids,
            query_direction,
            visitor,
            test_ids,
            test_direction,
        );
    });
}

pub(super) fn run_feature_set_props(package_graph: &'static PackageGraph) {
    let feature_graph = package_graph.feature_graph();
    proptest!(|(
        feature_set in feature_graph.proptest1_set_strategy(),
        direction in any::<DependencyDirection>(),
    )| {
        feature_set_props(feature_set, direction);
    });
}

pub(super) fn run_query_starts_from(graph: &'static PackageGraph) {
    proptest!(|(
        query_ids in hash_set(graph.proptest1_id_strategy(), 0..16),
        direction in any::<DependencyDirection>(),
        test_ids in vec(graph.proptest1_id_strategy(), 0..16),
    )| {
        query_starts_from(graph, query_ids, direction, test_ids);
    });
}

pub(super) fn run_feature_query_starts_from(package_graph: &'static PackageGraph) {
    let feature_graph = package_graph.feature_graph();
    proptest!(|(
        query_ids in hash_set(feature_graph.proptest1_id_strategy(), 0..16),
        direction in any::<DependencyDirection>(),
        test_ids in vec(feature_graph.proptest1_id_strategy(), 0..16),
    )| {
        query_starts_from(feature_graph, query_ids, direction, test_ids);
    });
}

/// Checks which dev-dependencies a `CargoSet` follows.
pub(super) fn run_cargo_set_dev_deps(graph: &'static PackageGraph) {
    let feature_graph = graph.feature_graph();
    proptest!(|(
        initial_ids in hash_set(graph.workspace().proptest1_id_strategy(), 1..8),
        initials_filter in prop::sample::select(StandardFeatures::VALUES.as_slice()),
        features_only in feature_graph.proptest1_set_strategy(),
        opts in graph.proptest1_cargo_options_strategy(),
    )| {
        let initials = graph
            .resolve_ids(initial_ids.iter().copied())
            .expect("valid package IDs")
            .to_feature_set(initials_filter);
        let cargo_set =
            CargoSet::new(initials, features_only, &opts).expect("valid omitted package IDs");

        for build_platform in [BuildPlatform::Target, BuildPlatform::Host] {
            assert_cargo_set_dev_deps(&cargo_set, build_platform);
            assert_cargo_set_links_in_features(&cargo_set, build_platform);
        }
    });
}

/// Test that all results of an into_iter_ids query depend on at least one of the ids in the query
/// set.
pub(super) fn depends_on<'g, G: GraphAssert<'g>>(
    graph: G,
    ids: &[G::Id],
    query_direction: DependencyDirection,
    iter_direction: DependencyDirection,
    query_indexes: Vec<Index>,
    msg: &str,
) {
    let msg = format!("{msg}: reachable means depends on");
    let reachable_ids = graph.ids(ids, query_direction, iter_direction);

    for index in query_indexes {
        let query_id = index.get(&reachable_ids);
        graph.assert_depends_on_any(ids, *query_id, query_direction, &msg);
    }
}

/// Cross-API consistency check for cycle reporting.
///
/// Asserts that `is_cyclic`, `all_cycles`, and `has_self_edge` all agree
/// about which nodes lie on cycles. This is the exact class of invariant
/// that #590 fixed: previously `is_cyclic(x, x)` was reflexively `true`
/// and `all_cycles` only reported multi-node SCCs, so the two disagreed
/// for single-node SCCs with self-loops. Sweeping every fixture for the
/// same divergence prevents the bug from recurring elsewhere.
pub(super) fn cycle_consistency<'g, G: GraphAssert<'g>>(graph: G, query_id: G::Id) {
    let all_cycles = graph.all_cycles();
    let cycle_members: HashSet<G::Id> = all_cycles.iter().flatten().copied().collect();

    // Invariant 1: `is_cyclic(x, x)` agrees with `all_cycles()` membership.
    let is_cyclic_self = graph.is_cyclic(query_id, query_id).expect("valid ID");
    assert_eq!(
        is_cyclic_self,
        cycle_members.contains(&query_id),
        "is_cyclic({query_id:?}, {query_id:?}) disagrees with all_cycles() membership",
    );

    // Invariant 2: a self-loop edge forces cycle membership.
    if graph.has_self_edge(query_id) {
        assert!(
            is_cyclic_self,
            "has_self_edge({query_id:?}) but is_cyclic({query_id:?}, {query_id:?}) is false",
        );
    }

    // Invariants 3-4 only apply when `query_id` actually lies on a cycle.
    let Some(cycle) = all_cycles.iter().find(|c| c.contains(&query_id)) else {
        return;
    };
    for &other in cycle {
        // 3. Every cycle member is individually cyclic.
        assert!(
            graph.is_cyclic(other, other).expect("valid ID"),
            "{other:?} is a cycle member but is_cyclic({other:?}, {other:?}) is false",
        );
        // 4. Every pair within a cycle is mutually cyclic.
        assert!(
            graph.is_cyclic(query_id, other).expect("valid IDs"),
            "{query_id:?} and {other:?} share a cycle but is_cyclic disagrees",
        );
    }
}

/// Cross-cycle disjointness check.
///
/// Cycles correspond to (non-trivial) SCCs, which partition the cyclic
/// subset of nodes -- so two IDs in different cycles must not be mutually
/// cyclic. The previous SCC-equivalence-based `is_cyclic` happened to
/// satisfy this for distinct IDs, but a future "simplification" that
/// reuses the SCC equivalence relation as the cycle predicate would
/// silently break invariant 1 above. This check ensures that the
/// partitioning side of the contract is preserved.
pub(super) fn cycle_partition<'g, G: GraphAssert<'g>>(graph: G, a_id: G::Id, b_id: G::Id) {
    let all_cycles = graph.all_cycles();
    let a_cycle = all_cycles.iter().position(|c| c.contains(&a_id));
    let b_cycle = all_cycles.iter().position(|c| c.contains(&b_id));

    // `is_cyclic(a, b)` is true iff both `a` and `b` lie on the same cycle.
    // For `a == b`, that's the same as "`a` is in any cycle" (covered by
    // `cycle_consistency`); for `a != b`, that's "both in the same cycle."
    let expected = matches!((a_cycle, b_cycle), (Some(a), Some(b)) if a == b);
    let actual = graph.is_cyclic(a_id, b_id).expect("valid IDs");
    assert_eq!(
        actual, expected,
        "is_cyclic({a_id:?}, {b_id:?}) disagrees with all_cycles() partition",
    );
}

/// Test depends_on and directly_depends_on semantics with the same ID.
pub(super) fn depends_on_same_id<'g, G: GraphAssert<'g>>(graph: G, query_id: G::Id) {
    graph.assert_depends_on(
        query_id,
        query_id,
        DependencyDirection::Forward,
        "depends_on for same ID returns true",
    );
    // `directly_depends_on(x, x)` returns true iff `x` has a self-loop edge.
    // Cross-check against `has_self_edge`, which is computed via a different
    // code path (iterating outgoing edges rather than `contains_edge`).
    let direct = graph
        .directly_depends_on(query_id, query_id)
        .expect("valid ID");
    assert_eq!(
        direct,
        graph.has_self_edge(query_id),
        "directly_depends_on({query_id:?}, {query_id:?}) must agree with whether \
         the graph has a self-loop edge on this ID",
    );
}

/// Test that all results of an into_iter_links query follow link order.
pub(super) fn link_order(
    graph: &PackageGraph,
    ids: &[&PackageId],
    query_direction: DependencyDirection,
    iter_direction: DependencyDirection,
    msg: &str,
) {
    let package_set = graph
        .query_directed(ids.iter().copied(), query_direction)
        .unwrap()
        .resolve();
    // If the query and iter directions are the same, the set of initial IDs may be expanded
    // in case of cycles. If they are the opposite, the set of initial IDs will be different as
    // well. Compute the root IDs from the graph in that case.
    let has_cycles = graph.cycles().all_cycles().count() > 0;
    let initials = if has_cycles || query_direction != iter_direction {
        package_set.root_ids(iter_direction).collect()
    } else {
        ids.to_vec()
    };
    let links = package_set.links(iter_direction);
    assert_link_order(
        links,
        initials,
        iter_direction,
        &format!("{msg}: link order"),
    );
}

/// Test that the results of an `root_ids` query don't depend on any other root.
pub(super) fn roots<'g, G: GraphAssert<'g>>(
    graph: G,
    ids: &[G::Id],
    query_direction: DependencyDirection,
    iter_direction: DependencyDirection,
    query_indexes: Vec<(Index, Index)>,
    msg: &str,
) -> prop::test_runner::TestCaseResult {
    let root_ids = graph.root_ids(ids, query_direction, iter_direction);
    let root_id_set: HashSet<_> = root_ids.iter().copied().collect();
    prop_assert_eq!(
        root_ids.len(),
        root_id_set.len(),
        "{}: root IDs should all be unique",
        msg
    );

    let root_metadatas = graph.root_metadatas(ids, query_direction, iter_direction);
    prop_assert_eq!(
        root_ids.len(),
        root_metadatas.len(),
        "{}: root IDs and metadatas should have the same count",
        msg
    );
    let root_id_set_2: HashSet<_> = root_metadatas
        .iter()
        .map(|metadata| metadata.id())
        .collect();
    prop_assert_eq!(
        root_id_set,
        root_id_set_2,
        "{}: root IDs and metadatas should return the same results",
        msg
    );

    prop_assert!(
        !root_ids.is_empty(),
        "ids is non-empty so root ids can't be empty either"
    );

    let topo_ids = graph.ids(ids, query_direction, iter_direction);
    assert_roots_in_topo_order(&root_ids, &topo_ids, msg);
    for (index1, index2) in query_indexes {
        let id1 = index1.get(&root_ids);
        let id2 = index2.get(&root_ids);
        if id1 != id2 {
            graph.assert_not_depends_on(*id1, *id2, query_direction, msg);
        }
    }
    Ok(())
}

pub(super) fn resolve_contains<'g, G: GraphAssert<'g>>(
    graph: G,
    query_ids: &[G::Id],
    direction: DependencyDirection,
    test_ids: &[G::Id],
) {
    let resolve_set = graph.resolve(query_ids, direction);
    for test_id in test_ids {
        if resolve_set.contains(*test_id) {
            graph.assert_depends_on_any(query_ids, *test_id, direction, "contains => depends on");
        } else {
            for query_id in query_ids {
                graph.assert_not_depends_on(
                    *query_id,
                    *test_id,
                    direction,
                    "not contains => not depends on",
                );
            }
        }
    }
}

#[derive(Clone, Debug)]
pub(super) enum ResolveTree<G: GraphAssert<'static>> {
    Resolve {
        initials: Vec<G::Id>,
        direction: DependencyDirection,
    },
    Union(Box<ResolveTree<G>>, Box<ResolveTree<G>>),
    Intersection(Box<ResolveTree<G>>, Box<ResolveTree<G>>),
    Difference(Box<ResolveTree<G>>, Box<ResolveTree<G>>),
    SymmetricDifference(Box<ResolveTree<G>>, Box<ResolveTree<G>>),
}

// The 'statics are required because prop_recursive requires the leaf to be 'static.
impl<G: GraphAssert<'static> + 'static> ResolveTree<G> {
    pub(super) fn strategy(
        id_strategy: impl Strategy<Value = G::Id> + 'static,
    ) -> impl Strategy<Value = ResolveTree<G>> + 'static {
        let leaf = (vec(id_strategy, 1..16), any::<DependencyDirection>()).prop_map(
            |(initials, direction)| ResolveTree::Resolve {
                initials,
                direction,
            },
        );
        leaf.prop_recursive(
            4,  // 4 levels deep
            16, // 2**4 = 16 nodes max
            2,  // 2 items per non-leaf node,
            |inner| {
                prop_oneof![
                    (inner.clone(), inner.clone())
                        .prop_map(|(a, b)| ResolveTree::Union(Box::new(a), Box::new(b))),
                    (inner.clone(), inner.clone())
                        .prop_map(|(a, b)| ResolveTree::Intersection(Box::new(a), Box::new(b))),
                    (inner.clone(), inner.clone())
                        .prop_map(|(a, b)| ResolveTree::Difference(Box::new(a), Box::new(b))),
                    (inner.clone(), inner).prop_map(|(a, b)| ResolveTree::SymmetricDifference(
                        Box::new(a),
                        Box::new(b)
                    )),
                ]
            },
        )
    }
}

pub(super) fn resolve_ops<G: GraphAssert<'static>>(graph: G, resolve_tree: ResolveTree<G>) {
    let (resolve, hashset) = resolve_ops_impl(graph, &resolve_tree);
    assert_eq!(
        resolve.len(),
        hashset.len(),
        "resolve and hashset lengths match"
    );
    let ids: HashSet<_> = resolve
        .ids(DependencyDirection::Forward)
        .into_iter()
        .collect();
    assert_eq!(ids, hashset, "operations on resolve and hashset match");
}

fn resolve_ops_impl<G: GraphAssert<'static>>(
    graph: G,
    resolve_tree: &ResolveTree<G>,
) -> (G::Set, HashSet<G::Id>) {
    match resolve_tree {
        ResolveTree::Resolve {
            initials,
            direction,
        } => {
            let resolve_set = graph.resolve(initials, *direction);
            let ids = resolve_set.ids(*direction).into_iter().collect();
            (resolve_set, ids)
        }
        ResolveTree::Union(a, b) => {
            let (resolve_a, hashset_a) = resolve_ops_impl(graph, a);
            let (resolve_b, hashset_b) = resolve_ops_impl(graph, b);
            (
                resolve_a.union(&resolve_b),
                hashset_a.union(&hashset_b).copied().collect(),
            )
        }
        ResolveTree::Intersection(a, b) => {
            let (resolve_a, hashset_a) = resolve_ops_impl(graph, a);
            let (resolve_b, hashset_b) = resolve_ops_impl(graph, b);
            (
                resolve_a.intersection(&resolve_b),
                hashset_a.intersection(&hashset_b).copied().collect(),
            )
        }
        ResolveTree::Difference(a, b) => {
            let (resolve_a, hashset_a) = resolve_ops_impl(graph, a);
            let (resolve_b, hashset_b) = resolve_ops_impl(graph, b);
            (
                resolve_a.difference(&resolve_b),
                hashset_a.difference(&hashset_b).copied().collect(),
            )
        }
        ResolveTree::SymmetricDifference(a, b) => {
            let (resolve_a, hashset_a) = resolve_ops_impl(graph, a);
            let (resolve_b, hashset_b) = resolve_ops_impl(graph, b);
            (
                resolve_a.symmetric_difference(&resolve_b),
                hashset_a
                    .symmetric_difference(&hashset_b)
                    .copied()
                    .collect(),
            )
        }
    }
}

pub(super) fn package_feature_set_roundtrip(
    package_graph: &PackageGraph,
    query_ids: Vec<&PackageId>,
    query_direction: DependencyDirection,
    mut visitor: Prop010LinkVisitor,
    test_ids: Vec<FeatureId>,
    test_direction: DependencyDirection,
) {
    let package_set = package_graph
        .query_directed(query_ids.iter().copied(), query_direction)
        .expect("valid package IDs")
        .resolve_with(&mut visitor);
    let all_feature_set = package_set.to_feature_set(StandardFeatures::All);
    let no_feature_set = package_set.to_feature_set(StandardFeatures::None);

    for test_id in test_ids {
        assert_eq!(
            package_set
                .contains(test_id.package_id())
                .expect("valid package ID"),
            all_feature_set.contains(test_id).expect("valid feature ID"),
            "all => package ID present == feature ID present"
        );

        assert_eq!(
            package_set
                .contains(test_id.package_id())
                .expect("valid package ID"),
            no_feature_set
                .contains((test_id.package_id(), FeatureLabel::Base))
                .expect("valid feature ID"),
            "none => package ID present == base feature ID present"
        );
    }

    let package_ids: Vec<_> = package_set.package_ids(test_direction).collect();
    let package_set_2 = all_feature_set.to_package_set();
    let package_ids_2: Vec<_> = package_set_2.package_ids(test_direction).collect();
    assert_eq!(package_ids, package_ids_2, "package IDs roundtrip");
}

pub(super) fn feature_set_props(feature_set: FeatureSet<'_>, direction: DependencyDirection) {
    // into_ids and into_packages_with_features match (after sorting).
    let mut feature_ids: Vec<_> = feature_set.feature_ids(direction).collect();
    let mut feature_ids_2: Vec<_> = feature_set
        .packages_with_features(direction)
        .flat_map(|feature_list| feature_list.into_iter())
        .collect();
    feature_ids.sort();
    feature_ids_2.sort();

    assert_eq!(
        feature_ids, feature_ids_2,
        "into_ids and into_packages_with_features match"
    );

    // to_package_set and into_packages_with_features match (without sorting).
    let package_set_ids: Vec<_> = feature_set
        .to_package_set()
        .package_ids(direction)
        .collect();
    let feature_set_ids: Vec<_> = feature_set
        .packages_with_features(direction)
        .map(|feature_list| {
            println!(
                "for id {}, features: {}",
                feature_list.package().id(),
                feature_list.display_features(),
            );
            feature_list.package().id()
        })
        .collect();
    assert_eq!(
        package_set_ids, feature_set_ids,
        "to_package_set and into_packages_with_features match"
    );
}

pub(super) fn query_starts_from<'g, G: GraphAssert<'g>>(
    graph: G,
    query_ids: HashSet<G::Id>,
    direction: DependencyDirection,
    test_ids: Vec<G::Id>,
) {
    let query = graph.query(query_ids.iter().copied(), direction);
    assert_eq!(query.direction(), direction, "query direction");

    for query_id in &query_ids {
        assert!(query.starts_from(*query_id), "starts from");
    }

    for test_id in test_ids {
        if !query_ids.contains(&test_id) {
            assert!(!query.starts_from(test_id), "does not start from");
        }
    }
}

/// Test that the dev-only links out of packages built on `build_platform` are
/// the dev-dependencies of the initials built there, and nothing else.
fn assert_cargo_set_dev_deps<'g>(cargo_set: &CargoSet<'g>, build_platform: BuildPlatform) {
    // Build dependencies aren't included here, since they can't be dev-only.
    let links: Vec<_> = match build_platform {
        BuildPlatform::Target => cargo_set
            .target_links()
            .chain(cargo_set.proc_macro_links())
            .collect(),
        BuildPlatform::Host => cargo_set.host_links().collect(),
    };
    // `PackageLink` doesn't implement `Ord`. A package can depend on another
    // one under several names, so the name is part of the key.
    let link_key = |link: PackageLink<'g>| (link.from().id(), link.to().id(), link.dep_name());
    let actual: BTreeSet<_> = links
        .into_iter()
        .filter(|link| link.dev_only())
        .map(link_key)
        .collect();

    let opts = &cargo_set.inputs().options;
    let platform_spec = match build_platform {
        BuildPlatform::Target => opts.target_platform(),
        BuildPlatform::Host => opts.host_platform(),
    };
    let omitted_ids: HashSet<_> = opts.omitted_packages().collect();
    let expected: BTreeSet<_> = cargo_set
        .initials()
        .to_package_set()
        .packages(DependencyDirection::Forward)
        .filter(|initial| {
            opts.include_dev()
                && is_initial_built_on(initial, opts.initials_platform(), build_platform)
        })
        .flat_map(|initial| initial.direct_links())
        .filter(|link| {
            // Dev-dependencies can't be optional, so `required_on` covers all
            // of them.
            let dev_status = link
                .req_for_kind(DependencyKind::Development)
                .status()
                .required_on(platform_spec);
            link.dev_only()
                && dev_status != EnabledTernary::Disabled
                && !omitted_ids.contains(link.to().id())
        })
        .map(link_key)
        .collect();

    assert_eq!(actual, expected, "dev-only links on {build_platform:?}");
}

/// Returns true if `initial` is built on `build_platform`, going by the
/// documentation for `InitialsPlatform`.
fn is_initial_built_on(
    initial: &PackageMetadata<'_>,
    initials_platform: InitialsPlatform,
    build_platform: BuildPlatform,
) -> bool {
    match (initials_platform, build_platform) {
        (InitialsPlatform::Host, BuildPlatform::Target) => false,
        (InitialsPlatform::Host, BuildPlatform::Host) => true,
        (InitialsPlatform::Standard, BuildPlatform::Target) => !initial.is_proc_macro(),
        (InitialsPlatform::Standard, BuildPlatform::Host) => initial.is_proc_macro(),
        (InitialsPlatform::ProcMacrosOnTarget, BuildPlatform::Target) => true,
        (InitialsPlatform::ProcMacrosOnTarget, BuildPlatform::Host) => initial.is_proc_macro(),
    }
}

/// Test that every package built on `build_platform`, going by the links and
/// direct dependencies of a `CargoSet`, is also in its features there.
fn assert_cargo_set_links_in_features(cargo_set: &CargoSet<'_>, build_platform: BuildPlatform) {
    let links: Vec<_> = match build_platform {
        BuildPlatform::Target => cargo_set.target_links().collect(),
        // Proc macros and build dependencies are built on the host, even if the
        // package that depends on them is built on the target.
        BuildPlatform::Host => cargo_set
            .host_links()
            .chain(cargo_set.proc_macro_links())
            .chain(cargo_set.build_dep_links())
            .collect(),
    };
    let direct_deps = cargo_set.platform_direct_deps(build_platform);
    let packages = cargo_set.platform_features(build_platform).to_package_set();

    let missing: BTreeSet<_> = links
        .iter()
        .map(|link| link.to().id())
        .chain(direct_deps.package_ids(DependencyDirection::Forward))
        .filter(|id| !packages.contains(id).expect("valid package ID"))
        .collect();
    assert_eq!(
        missing,
        BTreeSet::new(),
        "packages missing from {build_platform:?} features"
    );
}

// TODO: More tests for FeatureFilter implementations.
