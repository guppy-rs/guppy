// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use crate::{
    HakariBuilder, UnifyTargetHost,
    hakari::{DepFormatVersion, WorkspaceHackLineStyle},
};
use guppy::{
    PackageId,
    graph::{PackageGraph, cargo::CargoResolverVersion},
    platform::{Cfg, Platform, TargetFeatures},
};
use proptest::{
    collection::{hash_set, vec},
    prelude::*,
    sample::{Index, subsequence},
};

/// ## Helpers for property testing
///
/// The methods in this section allow random instances of a `HakariBuilder` to be generated, for use
/// in property-based testing scenarios.
///
/// Requires the `proptest1` feature to be enabled.
impl<'g> HakariBuilder<'g> {
    /// Returns a `Strategy` that generates random `HakariBuilder` instances based on this graph.
    ///
    /// Requires the `proptest1` feature to be enabled.
    ///
    /// ## Panics
    ///
    /// Panics if:
    /// * there are no packages in this `PackageGraph`, or
    /// * `hakari_id` is specified but it isn't known to the graph, or isn't in the workspace.
    pub fn proptest1_strategy(
        graph: &'g PackageGraph,
        hakari_id_strategy: impl Strategy<Value = Option<&'g PackageId>> + 'g,
    ) -> impl Strategy<Value = HakariBuilder<'g>> + 'g {
        // The first two are checked by packages in our fixtures. The third is a
        // `key="value"` cfg, so that we generate that form too.
        let cfgs = [
            "tokio_unstable",
            "tracing_unstable",
            "getrandom_backend=\"custom\"",
        ]
        .map(|cfg| cfg.parse::<Cfg>().expect("cfg is valid"));
        let cfgs = subsequence(cfgs.to_vec(), 0..=2);

        (
            hakari_id_strategy,
            vec(Platform::strategy(any::<TargetFeatures>()), 0..4),
            any::<CargoResolverVersion>(),
            hash_set(graph.proptest1_id_strategy(), 0..8),
            hash_set(graph.proptest1_id_strategy(), 0..8),
            any::<UnifyTargetHost>(),
            any::<bool>(),
            any::<DepFormatVersion>(),
            any::<WorkspaceHackLineStyle>(),
            // Add new strategies at the end. That way, the earlier ones still
            // generate the same values, and the diff of the regenerated
            // fixtures only shows what's new.
            vec((any::<Index>(), any::<TargetFeatures>(), cfgs), 0..=2),
        )
            .prop_map(
                move |(
                    hakari_id,
                    mut platforms,
                    version,
                    traversal_excludes,
                    final_excludes,
                    unify_target_host,
                    output_single_feature,
                    dep_format_version,
                    line_style,
                    same_triple,
                )| {
                    // Give some platforms the same triple as an earlier one, so
                    // that they share a section of the output.
                    if !platforms.is_empty() {
                        for (index, target_features, cfgs) in same_triple {
                            let triple = index.get(&platforms).triple().clone();
                            let mut platform = Platform::from_triple(triple, target_features);
                            platform.add_cfgs(cfgs);
                            platforms.push(platform);
                        }
                    }

                    let mut builder = HakariBuilder::new(graph, hakari_id)
                        .expect("HakariBuilder::new returned an error");
                    builder
                        .set_platforms(platforms)
                        .expect("all platforms are valid")
                        .set_resolver(version)
                        .add_traversal_excludes(traversal_excludes)
                        .expect("traversal excludes obtained from PackageGraph should work")
                        .add_final_excludes(final_excludes)
                        .expect("final excludes obtained from PackageGraph should work")
                        .set_unify_target_host(unify_target_host)
                        .set_dep_format_version(dep_format_version)
                        .set_workspace_hack_line_style(line_style)
                        .set_output_single_feature(output_single_feature);
                    builder
                },
            )
    }
}

#[cfg(all(test, feature = "cli-support"))]
mod test {
    use super::*;
    use crate::{
        HakariOutputOptions,
        summaries::{HakariBuilderSummary, HakariConfig, OutputOptionsSummary},
    };
    use fixtures::json::JsonFixture;
    use guppy::{
        graph::{DependencyDirection, PackageMetadata},
        platform::{CfgKeyValue, CfgName},
    };
    use indexmap::IndexSet;
    use proptest::{
        collection::{btree_map, btree_set},
        option,
        sample::select,
    };
    use serde::Deserialize;
    use std::collections::HashSet;

    /// Ensure that HakariBuilder roundtrips to its summary format.
    #[test]
    fn builder_summary_roundtrip() {
        for (&name, fixture) in JsonFixture::all_fixtures() {
            let graph = fixture.graph();
            let workspace = graph.workspace();
            let strategy = HakariBuilder::proptest1_strategy(
                graph,
                option::of(workspace.proptest1_id_strategy()),
            );
            proptest!(|(builder in strategy)| {
                let summary = builder.to_summary();
                let builder2 = summary.to_hakari_builder(graph).unwrap_or_else(|err| {
                    panic!("for fixture {name}, summary -> builder conversion failed: {err}");
                });
                let summary2 = builder2.to_summary();
                assert_eq!(summary, summary2, "summary roundtripped correctly");

                let toml = summary.to_string().unwrap_or_else(|err| {
                    panic!("for fixture {name}, summary -> TOML conversion failed: {err}");
                });
                let summary3: HakariBuilderSummary = toml::from_str(&toml).unwrap_or_else(|err| {
                    panic!("for fixture {name}, TOML -> summary conversion failed: {err}\n{toml}");
                });
                assert_eq!(summary, summary3, "summary roundtripped through:\n{toml}");
            });
        }
    }

    /// Ensures that platforms with flags and target features roundtrip through
    /// the summary written as a comment in the workspace-hack's Cargo.toml.
    #[test]
    fn platform_options_roundtrip_through_comment() {
        let graph = JsonFixture::metadata1().graph();
        let platform = (
            Platform::strategy(any::<TargetFeatures>()),
            btree_set(cfg_strategy(), 0..4),
            any::<bool>(),
        )
            .prop_map(|(mut platform, cfgs, debug_assertions)| {
                platform.add_cfgs(cfgs);
                platform.set_debug_assertions(debug_assertions);
                platform
            });
        proptest!(|(platforms in vec(platform, 0..4))| {
            let mut builder = HakariBuilder::new(graph, None).expect("builder created");
            builder
                .set_platforms(platforms.iter().cloned())
                .expect("platforms are valid");
            let summary = builder.to_summary();

            let mut comment = String::new();
            summary.write_comment(&mut comment).expect("comment written");
            let mut uncommented = String::new();
            for line in comment.lines() {
                let line = line.strip_prefix('#').expect("line is a comment");
                uncommented.push_str(line.strip_prefix(' ').unwrap_or(line));
                uncommented.push('\n');
            }

            let summary2: HakariBuilderSummary =
                toml::from_str(&uncommented).expect("comment is valid TOML");
            prop_assert_eq!(&summary, &summary2);
            let builder2 = summary2
                .to_hakari_builder(graph)
                .expect("summary converted to a builder");
            let platforms2: Vec<_> = builder2.platforms().cloned().collect();
            prop_assert_eq!(platforms, platforms2);
        });
    }

    /// Ensure that HakariBuilder's traversal_excludes and is_traversal_excluded match up.
    #[test]
    fn traversal_excludes() {
        for (&name, fixture) in JsonFixture::all_fixtures() {
            let graph = fixture.graph();
            let workspace = graph.workspace();
            let strategy = HakariBuilder::proptest1_strategy(
                graph,
                option::of(workspace.proptest1_id_strategy()),
            );
            proptest!(|(builder in strategy, queries in vec(graph.proptest1_id_strategy(), 0..64))| {
                // Ensure that the hakari package is omitted.
                if let Some(package) = builder.hakari_package() {
                    assert!(
                        builder.is_traversal_excluded(package.id()).expect("valid package ID"),
                        "for fixture {name}, hakari package is excluded from traversals",
                    );
                }
                // Ensure that omits_package and omitted_packages match.
                let traversal_excludes: HashSet<_> = builder.traversal_excludes().collect();
                for query_id in queries {
                    assert_eq!(
                        traversal_excludes.contains(query_id),
                        builder.is_traversal_excluded(query_id).expect("valid package ID"),
                        "for fixture {name}, traversal_excludes and is_traversal_excluded match",
                    );
                }
            });
        }
    }

    /// Ensure that the structural excludes are exactly the third-party
    /// packages that reach the hakari package or a managed member.
    #[test]
    fn structural_excludes() {
        for (&name, fixture) in JsonFixture::all_fixtures() {
            let graph = fixture.graph();
            let workspace = graph.workspace();
            let strategy = HakariBuilder::proptest1_strategy(
                graph,
                option::of(workspace.proptest1_id_strategy()),
            );
            proptest!(|(builder in strategy)| {
                // This checks the reverse query itself rather than going
                // through compute(), since the latter is quite slow especially
                // in debug mode.
                let structural_excludes = builder.make_structural_excludes().cycle_forming;

                let is_root = |package: &PackageMetadata<'_>| {
                    builder
                        .hakari_package()
                        .is_some_and(|hakari_package| hakari_package.id() == package.id())
                        || builder.is_managed_member(package)
                };

                let reaches_root = |package: &PackageMetadata<'_>| {
                    package
                        .to_package_query(DependencyDirection::Forward)
                        .resolve_with_fn(|_, link| !link.dev_only())
                        .packages(DependencyDirection::Forward)
                        .any(|dep| is_root(&dep))
                };

                // Soundness -- every ID in the set is a third-party package
                // that really does reach a root.
                for package_id in &structural_excludes {
                    let package = graph.metadata(package_id).expect("valid package ID");
                    assert!(
                        !package.in_workspace(),
                        "for fixture {name}, structurally excluded {} is a third-party package",
                        package.name(),
                    );
                    assert!(
                        reaches_root(&package),
                        "for fixture {name}, structurally excluded {} reaches the hakari package \
                         or a managed member",
                        package.name(),
                    );
                }

                // Completeness -- non-dev links are acyclic, so it is enough to
                // check that no third-party package outside the set has a
                // non-dev link to a root or to a member of the set. Workspace
                // packages are never in the set, so links into the workspace
                // are checked with a forward query instead; dedupe them since
                // that query is the expensive part.
                let mut workspace_targets = HashSet::new();
                for package in graph.packages() {
                    if package.in_workspace() || structural_excludes.contains(package.id()) {
                        continue;
                    }
                    for link in package.direct_links() {
                        if link.dev_only() {
                            continue;
                        }
                        let to = link.to();
                        assert!(
                            !is_root(&to),
                            "for fixture {name}, {} isn't structurally excluded, so it has no \
                             non-dev link to root {}",
                            package.name(),
                            to.name(),
                        );
                        assert!(
                            !structural_excludes.contains(to.id()),
                            "for fixture {name}, {} isn't structurally excluded, so it has no \
                             non-dev link to structurally excluded {}",
                            package.name(),
                            to.name(),
                        );
                        if to.in_workspace() {
                            workspace_targets.insert(to.id());
                        }
                    }
                }
                for package_id in workspace_targets {
                    let package = graph.metadata(package_id).expect("valid package ID");
                    assert!(
                        !reaches_root(&package),
                        "for fixture {name}, workspace package {} is reached by a \
                         third-party package that isn't structurally excluded, so it must not \
                         reach a root itself",
                        package.name(),
                    );
                }
            });
        }
    }

    #[derive(Debug, Deserialize)]
    struct FlattenedHakariConfig {
        #[serde(flatten)]
        builder: HakariBuilderSummary,
        #[serde(flatten)]
        output: OutputOptionsSummary,
    }

    // Ensure that the set of configs accepted by `HakariConfig`'s hand-written
    // `Deserialize` and a derive with two serde(flatten)s matches.
    #[test]
    fn config_deserialize_matches_flatten() {
        let graph = JsonFixture::metadata1().graph();
        let strategy = (
            HakariBuilder::proptest1_strategy(
                graph,
                option::of(graph.workspace().proptest1_id_strategy()),
            ),
            btree_map(any::<String>(), any::<String>(), 0..3),
            any::<(bool, bool, bool)>(),
            vec(
                (any::<Index>(), select(vec!["version", "unknown-key"])),
                0..3,
            ),
        );
        proptest!(|((builder, registries, output, moves) in strategy)| {
            let mut summary = builder.to_summary();
            summary.registries = registries;
            let (exact_versions, absolute_paths, builder_summary) = output;
            let config = HakariConfig {
                builder: summary,
                output: OutputOptionsSummary::new(&HakariOutputOptions {
                    exact_versions,
                    absolute_paths,
                    builder_summary,
                }),
            };
            let mut table =
                toml::Table::try_from(&config).expect("config serialized to a TOML table");
            let keys: Vec<String> = table.keys().cloned().collect();
            for (from, to) in &moves {
                if let Some(value) = table.remove(from.get(&keys)) {
                    table.insert((*to).to_owned(), value);
                }
            }
            let document = toml::to_string(&table).expect("table serialized to TOML");

            let parsed = document.parse::<HakariConfig>().ok();
            let flattened = toml::from_str::<FlattenedHakariConfig>(&document)
                .ok()
                .map(|FlattenedHakariConfig { builder, output }| HakariConfig { builder, output });
            assert_eq!(
                parsed, flattened,
                "HakariConfig and the flattened reference agree (None means rejected) on:\n\
                 {document}",
            );
            if moves.is_empty() {
                assert_eq!(parsed, Some(config), "config roundtripped through:\n{document}");
            }
        });
    }

    /// Tests that repeating a platform doesn't change the output.
    #[test]
    fn repeated_platforms_match_deduplicated() {
        // compute() is slow in debug mode, so only use fixtures whose output
        // often has platform-specific sections.
        for fixture in [
            JsonFixture::metadata_guppy_78cb7e8(),
            JsonFixture::metadata_guppy_869476c(),
        ] {
            let name = fixture.name();
            let graph = fixture.graph();
            let workspace = graph.workspace();
            let strategy = (
                HakariBuilder::proptest1_strategy(
                    graph,
                    option::of(workspace.proptest1_id_strategy()),
                ),
                vec(Platform::strategy(any::<TargetFeatures>()), 1..4),
                vec(any::<Index>(), 1..8),
                any::<Index>(),
                any::<Index>(),
            );
            proptest!(ProptestConfig::with_cases(32), |(
                (mut repeated, pool, picks, repeat_from, repeat_to) in strategy
            )| {
                let mut platforms: Vec<Platform> =
                    picks.iter().map(|pick| pick.get(&pool).clone()).collect();
                // Repeat one of the platforms, so that there's always a repeat.
                let repeat = repeat_from.get(&platforms).clone();
                platforms.insert(repeat_to.index(platforms.len() + 1), repeat);
                let distinct: IndexSet<Platform> = platforms.iter().cloned().collect();

                let mut deduplicated = repeated.clone();
                repeated.set_platforms(platforms).expect("all platforms are valid");
                deduplicated.set_platforms(distinct).expect("all platforms are valid");

                let mut options = HakariOutputOptions::new();
                options.set_absolute_paths(true);
                let repeated_toml = repeated
                    .compute()
                    .to_toml_string(&options)
                    .expect("TOML generated");
                let deduplicated_toml = deduplicated
                    .compute()
                    .to_toml_string(&options)
                    .expect("TOML generated");
                assert_eq!(
                    repeated_toml, deduplicated_toml,
                    "for fixture {name}, repeating platforms doesn't change the output",
                );
            });
        }
    }

    /// Returns a random cfg.
    ///
    /// About half of the `key="value"` cfgs have a value made up mostly of
    /// characters that are treated specially in flags or in TOML strings, such as
    /// `'` and `\`.
    fn cfg_strategy() -> impl Strategy<Value = Cfg> {
        let name = "[a-c]{1,2}".prop_map(|name| CfgName::new(name).expect("name is valid"));
        let value = prop_oneof!["[a'\\\\\t\r`=() -]{0,6}", any::<String>()];
        let key_value = ("[a-c]{1,2}", value).prop_filter_map("value is valid", |(key, value)| {
            CfgKeyValue::new(key, value).ok()
        });
        prop_oneof![name.prop_map(Cfg::Name), key_value.prop_map(Cfg::KeyValue)]
    }
}
