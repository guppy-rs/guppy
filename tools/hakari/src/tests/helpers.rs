// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use crate::{
    DepFormatVersion, Hakari, HakariBuilder, HakariOutputOptions,
    internals::{InputPlatform, OutputPlatform},
};
use camino::Utf8Path;
use camino_tempfile::Utf8TempDir;
use fixtures::json::JsonFixture;
use guppy::{
    MetadataCommand,
    graph::{PackageGraph, cargo::BuildPlatform},
    platform::{Cfg, Platform, TargetFeatures},
};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
};

pub(super) const SHARED_TRIPLE: &str = "x86_64-unknown-linux-gnu";

pub(crate) struct TempWorkspace {
    dir: Utf8TempDir,
}

impl TempWorkspace {
    pub(crate) fn new(third_party: &[(&str, &str)], members: &[(&str, &str)]) -> Self {
        let dir = Utf8TempDir::with_prefix("hakari-").expect("temp dir created");
        for (name, manifest) in third_party {
            write_package(&dir.path().join("third-party").join(name), name, manifest);
        }
        let root = dir.path().join("workspace");
        for (name, manifest) in members {
            // Like `cargo hakari manage-deps`, make every member depend on
            // the workspace-hack. Then every member also builds the
            // packages that the workspace-hack lists. For example, a member
            // that only built a package for the host might start building
            // it for the target too.
            //
            // Without the dependency, verification turns on the
            // workspace-hack's features, but it doesn't build a package
            // only because the workspace-hack lists it. So it could miss a
            // problem.
            let manifest = format!(
                "{manifest}\n[dependencies.workspace-hack]\npath = \"../workspace-hack\"\n"
            );
            write_package(&root.join(name), name, &manifest);
        }
        write_package(&root.join("workspace-hack"), "workspace-hack", "");
        fs::write(
            root.join("Cargo.toml"),
            "[workspace]\nresolver = \"2\"\nmembers = [\"*\"]\n",
        )
        .expect("workspace manifest written");
        Self { dir }
    }

    pub(crate) fn graph(&self) -> PackageGraph {
        MetadataCommand::new()
            .manifest_path(self.dir.path().join("workspace/Cargo.toml"))
            .build_graph()
            .expect("package graph built")
    }

    /// Runs hakari with one platform for each element of `flags`, all with
    /// the same triple, and checks that the output matches `expected` and
    /// passes verification.
    pub(super) fn assert_output_verifies(
        &self,
        flags: &[Option<&'static str>],
        expected: &[OutputSection<'_>],
    ) {
        let graph = self.graph();
        let hakari = shared_triple_builder(&graph, flags).compute();

        assert_eq!(OutputSection::all(&hakari), expected, "the output matches");

        self.assert_verifies(flags, &hakari);
    }

    /// Writes the output to the workspace-hack, and checks that it passes
    /// verification with the platforms in `flags`.
    pub(super) fn assert_verifies(&self, flags: &[Option<&'static str>], hakari: &Hakari<'_>) {
        let toml = hakari
            .to_toml_string(&HakariOutputOptions::new())
            .expect("TOML generated");
        write_package(
            &self.dir.path().join("workspace/workspace-hack"),
            "workspace-hack",
            &toml,
        );
        let graph = self.graph();
        let mut builder = shared_triple_builder(&graph, flags);
        builder
            .set_resolver(hakari.builder().resolver())
            .set_unify_target_host(hakari.builder().unify_target_host());
        builder
            .add_final_excludes(hakari.builder().final_excludes())
            .expect("final excludes are in the graph");
        if let Err(errs) = builder.verify() {
            panic!(
                "generated workspace-hack verifies, but these packages failed: {:?}\n{toml}",
                errs.dependency_ids
            );
        }
    }
}

fn write_package(dir: &Utf8Path, name: &str, manifest: &str) {
    fs::create_dir_all(dir.join("src")).expect("package directory created");
    fs::write(dir.join("src/lib.rs"), "").expect("lib.rs written");
    // Cargo (and therefore guppy) only considers build dependencies if
    // there's a build script.
    fs::write(dir.join("build.rs"), "fn main() {}\n").expect("build.rs written");
    fs::write(
        dir.join("Cargo.toml"),
        format!("[package]\nname = \"{name}\"\nversion = \"0.1.0\"\n\n{manifest}"),
    )
    .expect("package manifest written");
}

/// Creates a workspace where `one` builds `leaf` with `y`, and `two` builds
/// it without `y`.
///
/// On platforms that match `target`, both of them build `leaf` with `y`, and
/// `x` with `p`. `leaf` always turns on `x` without `p`.
///
/// `one_extra` and `two_extra` are more dependencies for `one` and `two` on
/// platforms that match `target`.
pub(super) fn top_level_leaf_workspace(
    target: &str,
    one_extra: &str,
    two_extra: &str,
) -> TempWorkspace {
    let [one, two] = [(r#"["y"]"#, one_extra), ("[]", two_extra)].map(|(leaf_features, extra)| {
        format!(
            r#"
                [dependencies]
                leaf = {{ path = "../../third-party/leaf", features = {leaf_features} }}

                [target.'{target}'.dependencies]
                leaf = {{ path = "../../third-party/leaf", features = ["y"] }}
                x = {{ path = "../../third-party/x", features = ["p"] }}
                {extra}
                "#
        )
    });
    TempWorkspace::new(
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
                "via-p",
                r#"
                [features]
                q = []

                [dependencies]
                x = { path = "../x", features = ["p"] }
                "#,
            ),
            ("x", "[features]\np = []\n"),
            ("z", "[features]\nq = []\n"),
        ],
        &[("one", &one), ("two", &two)],
    )
}

pub(super) fn shared_triple_platform(
    target_features: TargetFeatures,
    flag: Option<&str>,
) -> Platform {
    let mut platform = Platform::new(SHARED_TRIPLE, target_features).expect("triple is known");
    platform.add_cfgs(flag.map(|flag| flag.parse().expect("flag is a valid cfg")));
    platform
}

pub(crate) fn shared_triple_builder<'g>(
    graph: &'g PackageGraph,
    flags: &[Option<&'static str>],
) -> HakariBuilder<'g> {
    let hakari_package = graph
        .workspace()
        .member_by_name("workspace-hack")
        .expect("workspace-hack is a member");
    let mut builder =
        HakariBuilder::new(graph, Some(hakari_package.id())).expect("builder created");
    builder.set_dep_format_version(DepFormatVersion::latest());
    let platforms = flags
        .iter()
        .map(|&flag| shared_triple_platform(TargetFeatures::Unknown, flag));
    builder
        .set_platforms(platforms)
        .expect("platforms are valid");
    builder
}

pub(super) fn reverse_dep_builder() -> HakariBuilder<'static> {
    let fixture = JsonFixture::metadata_hakari_reverse_dep();
    let hakari_id = fixture
        .details()
        .hakari_package()
        .expect("hakari-reverse-dep fixture names a hakari package");
    HakariBuilder::new(fixture.graph(), Some(hakari_id)).expect("hakari builder is created")
}

/// The ways a package is built on one input platform.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct ComputedBuild<'a> {
    pub(super) flags: Vec<&'a str>,
    pub(super) package: &'a str,
    pub(super) target_features: Vec<BTreeSet<&'a str>>,
    pub(super) host_features: Vec<BTreeSet<&'a str>>,
}

impl<'a> ComputedBuild<'a> {
    /// Returns everything in the computed map. All the packages in it must
    /// be platform-specific.
    pub(super) fn all(hakari: &'a Hakari<'_>) -> Vec<Self> {
        // List all the packages for one platform before the next platform.
        let mut by_platform = BTreeMap::new();
        for ((package_id, input), builds) in hakari
            .computed_map
            .chunk_by_key(|build| (build.package_id, build.input))
        {
            let mut target_features = Vec::new();
            let mut host_features = Vec::new();
            for build in builds {
                match build.build_platform {
                    BuildPlatform::Target => &mut target_features,
                    BuildPlatform::Host => &mut host_features,
                }
                .push(build.features.iter().copied().collect());
            }

            let idx = match input {
                InputPlatform::Always => {
                    panic!("{package_id} is only built on specific platforms")
                }
                InputPlatform::Platform(idx) => idx,
            };
            let platform = hakari.input_platform(idx).expect("index is valid");
            let package = hakari
                .builder()
                .graph()
                .metadata(package_id)
                .expect("package is in the graph");
            by_platform.insert(
                (input, package_id),
                Self {
                    flags: platform.cfgs().map(cfg_name).collect(),
                    package: package.name(),
                    target_features,
                    host_features,
                },
            );
        }
        by_platform.into_values().collect()
    }
}

fn cfg_name(cfg: &Cfg) -> &str {
    match cfg {
        Cfg::Name(name) => name.as_str(),
        Cfg::KeyValue(pair) => panic!("expected a name, found {pair}"),
    }
}

/// One dependency section of the generated output.
#[derive(Debug, Eq, PartialEq)]
pub(super) struct OutputSection<'a> {
    /// `None` if not a `[target.<triple>]` section.
    pub(super) triple: Option<&'a str>,
    pub(super) build_platform: BuildPlatform,
    /// Package names, and the features listed for each.
    pub(super) packages: BTreeMap<&'a str, BTreeSet<&'a str>>,
}

impl<'a> OutputSection<'a> {
    pub(super) fn all(hakari: &'a Hakari<'_>) -> Vec<Self> {
        hakari
            .output_map
            .chunk_by_key(|dependency| dependency.output_key)
            .map(|(output_key, section)| {
                let triple = match output_key.platform {
                    OutputPlatform::Always => None,
                    OutputPlatform::Platform(idx) => {
                        Some(hakari.output_triple(idx).expect("index is valid"))
                    }
                };
                Self {
                    triple,
                    build_platform: output_key.build_platform,
                    packages: section
                        .map(|dependency| (dependency.package.name(), dependency.features.clone()))
                        .collect(),
                }
            })
            .collect()
    }
}
