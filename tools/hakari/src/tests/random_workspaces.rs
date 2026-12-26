// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use super::helpers::{TempWorkspace, shared_triple_builder};
use crate::{UnifyTargetHost, hakari::resolver_ignores_platforms};
use guppy::graph::cargo::CargoResolverVersion;
use proptest::{
    collection::{btree_map, vec},
    option,
    prelude::*,
    sample::{select, subsequence},
};

/// Returns random dependencies on the packages in `names` for one of the
/// `targets`, as sections of a manifest. All of these packages must have
/// features `p` and `q`.
///
/// A target of `None` means every platform.
fn random_dependencies(
    names: &'static [&'static str],
    targets: &'static [Option<&'static str>],
) -> impl Strategy<Value = String> {
    let section = prop_oneof![
        3 => Just("dependencies"),
        1 => Just("build-dependencies"),
    ];
    let features = subsequence(vec!["p", "q"], 0..=2);
    btree_map(
        (select(targets), section, select(names)),
        features,
        0..=2 * names.len(),
    )
    .prop_map(|deps| {
        let mut manifest = String::new();
        for ((target, section, name), features) in deps {
            let table = match target {
                Some(target) => format!("target.'{target}'.{section}"),
                None => section.to_owned(),
            };
            manifest.push_str(&format!(
                "[{table}.{name}]\n\
                 path = \"../../third-party/{name}\"\n\
                 features = {features:?}\n",
            ));
        }
        manifest
    })
}

/// Tests that the output passes verification for random workspaces.
#[test]
fn random_workspace_output_verifies() {
    const ANY_TARGET: &[Option<&str>] = &[
        None,
        Some("cfg(unix)"),
        Some("cfg(windows)"),
        Some("cfg(my_flag)"),
        Some("cfg(not(my_flag))"),
    ];
    // `cfg(unix)` isn't here because every member also gets `unix_deps`,
    // which use it. If it were here, a manifest could define a table such
    // as `[target.'cfg(unix)'.dependencies.a]` twice, which TOML doesn't
    // allow.
    const MEMBER_TARGET: &[Option<&str>] = &[None, Some("cfg(my_flag)"), Some("cfg(not(my_flag))")];
    let strategy = any::<CargoResolverVersion>().prop_flat_map(|resolver| {
        // With version 1 of the resolver, `member_deps` has no
        // platform-specific dependencies, because they can run into a known
        // bug in hakari.
        //
        // For example, say that a member depends on `a` with `p` only if
        // `my_flag` is on. Without `my_flag`, that member only builds `a`
        // because the workspace-hack lists it. Version 1 still turns on `p`
        // in that build, but hakari misses it.
        //
        // `unix_deps` can still use `cfg(unix)`. Every member has the same
        // `unix_deps`, so whatever features version 1 turns on because of
        // them, it turns on for every member that builds the package. So
        // even if hakari misses one of those features, it can't make one
        // member differ from another.
        let member_targets = if resolver_ignores_platforms(resolver) {
            &[None]
        } else {
            MEMBER_TARGET
        };
        (
            random_dependencies(&["b", "c"], ANY_TARGET),
            random_dependencies(&["c"], ANY_TARGET),
            (any::<[bool; 3]>(), any::<UnifyTargetHost>()),
            vec(random_dependencies(&["a", "b", "c"], member_targets), 2..4),
            // Every member has these dependencies as well. They make it more likely
            // that a package is built in several ways in general, but only in one
            // way on Linux. In that case, the top-level section has the package but
            // the Linux section doesn't.
            random_dependencies(&["a", "b", "c"], &[Some("cfg(unix)")]),
            Just(resolver),
            option::of(select(vec!["a", "b", "c"])),
            vec(select(vec![None, Some("my_flag")]), 1..4),
        )
    });
    // Each case runs `cargo metadata` twice, which is slow.
    proptest!(ProptestConfig::with_cases(128), |(
        (
            a_deps, b_deps, (proc_macros, unify), member_deps, unix_deps,
            resolver, final_exclude, flags,
        ) in strategy
    )| {
        let third_party: Vec<_> = ["a", "b", "c"]
            .into_iter()
            .zip([a_deps.as_str(), b_deps.as_str(), ""])
            .zip(proc_macros)
            .map(|((name, deps), proc_macro)| {
                let manifest = format!(
                    "[lib]\nproc-macro = {proc_macro}\n\
                     [features]\np = []\nq = []\n\
                     {deps}"
                );
                (name, manifest)
            })
            .collect();
        let members: Vec<_> = ["one", "two", "three"]
            .into_iter()
            .zip(&member_deps)
            .map(|(name, deps)| (name, format!("{deps}{unix_deps}")))
            .collect();
        let workspace = TempWorkspace::new(
            &third_party
                .iter()
                .map(|(name, manifest)| (*name, manifest.as_str()))
                .collect::<Vec<_>>(),
            &members
                .iter()
                .map(|(name, manifest)| (*name, manifest.as_str()))
                .collect::<Vec<_>>(),
        );
        let graph = workspace.graph();
        let mut builder = shared_triple_builder(&graph, &flags);
        builder.set_resolver(resolver).set_unify_target_host(unify);
        builder
            .add_final_excludes(
                graph
                    .packages()
                    .filter(|package| Some(package.name()) == final_exclude)
                    .map(|package| package.id()),
            )
            .expect("final exclude is in the graph");
        workspace.assert_verifies(&flags, &builder.compute());
    });
}
