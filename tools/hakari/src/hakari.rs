// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use crate::{
    CargoTomlError, HakariCargoToml, PlatformError, TomlOutError,
    explain::HakariExplain,
    platforms::{InputPlatform, InputPlatformIdx, OutputPlatform, OutputPlatformIdx, PlatformMap},
    registry::Registry,
    toml_name_map,
    toml_out::{HakariOutputOptions, TomlNameEntry, write_toml},
};
use debug_ignore::DebugIgnore;
use guppy::{
    DependencyKind, PackageId,
    graph::{
        DependencyDirection, PackageGraph, PackageMetadata,
        cargo::{BuildPlatform, CargoOptions, CargoResolverVersion, CargoSet, InitialsPlatform},
        feature::{FeatureId, FeatureLabel, FeatureSet, StandardFeatures, named_feature_filter},
    },
    platform::{EnabledTernary, Platform, PlatformSpec},
};
use iddqd::{BiHashMap, IdOrdMap};
use rayon::prelude::*;
use std::{
    collections::{BTreeMap, BTreeSet, HashSet},
    fmt,
    sync::Arc,
};

/// Configures and constructs [`Hakari`](Hakari) instances.
///
/// This struct provides a number of options that determine how `Hakari` instances are generated.
#[derive(Clone, Debug)]
pub struct HakariBuilder<'g> {
    graph: DebugIgnore<&'g PackageGraph>,
    hakari_package: Option<PackageMetadata<'g>>,
    pub(crate) platforms: PlatformMap,
    resolver: CargoResolverVersion,
    pub(crate) verify_mode: bool,
    pub(crate) traversal_excludes: HashSet<&'g PackageId>,
    final_excludes: HashSet<&'g PackageId>,
    pub(crate) registries: BiHashMap<Registry, ahash::RandomState>,
    unify_target_host: UnifyTargetHost,
    output_single_feature: bool,
    pub(crate) dep_format_version: DepFormatVersion,
    pub(crate) workspace_hack_line_style: WorkspaceHackLineStyle,
}

impl<'g> HakariBuilder<'g> {
    /// Creates a new `HakariBuilder` instance from a `PackageGraph`.
    ///
    /// The Hakari package itself is usually present in the workspace. If so, specify its
    /// package ID, otherwise pass in `None`.
    ///
    /// Returns an error if a Hakari package ID is specified but it isn't known to the graph, or
    /// isn't in the workspace.
    pub fn new(
        graph: &'g PackageGraph,
        hakari_id: Option<&PackageId>,
    ) -> Result<Self, guppy::Error> {
        let hakari_package = hakari_id
            .map(|package_id| {
                let package = graph.metadata(package_id)?;
                if !package.in_workspace() {
                    return Err(guppy::Error::UnknownWorkspaceName(
                        package.name().to_string(),
                    ));
                }
                Ok(package)
            })
            .transpose()?;

        Ok(Self {
            graph: DebugIgnore(graph),
            hakari_package,
            platforms: PlatformMap::default(),
            resolver: CargoResolverVersion::V2,
            verify_mode: false,
            traversal_excludes: HashSet::new(),
            final_excludes: HashSet::new(),
            registries: BiHashMap::default(),
            unify_target_host: UnifyTargetHost::default(),
            output_single_feature: false,
            dep_format_version: DepFormatVersion::default(),
            workspace_hack_line_style: WorkspaceHackLineStyle::default(),
        })
    }

    /// Returns the `PackageGraph` used to construct this `Hakari` instance.
    pub fn graph(&self) -> &'g PackageGraph {
        // This is a spurious clippy lint on Rust 1.65.0
        #[allow(clippy::explicit_auto_deref)]
        *self.graph
    }

    /// Returns the Hakari package, or `None` if it wasn't passed into [`new`](Self::new).
    pub fn hakari_package(&self) -> Option<&PackageMetadata<'g>> {
        self.hakari_package.as_ref()
    }

    /// Reads the existing TOML file for the Hakari package from disk, returning a
    /// `HakariCargoToml`.
    ///
    /// This can be used with [`Hakari::to_toml_string`](Hakari::to_toml_string) to manage the
    /// contents of the Hakari package's TOML file on disk.
    ///
    /// Returns an error if there was an issue reading the TOML file from disk, or `None` if
    /// this builder was created without a Hakari package.
    pub fn read_toml(&self) -> Option<Result<HakariCargoToml, CargoTomlError>> {
        let hakari_package = self.hakari_package()?;
        let workspace_path = hakari_package
            .source()
            .workspace_path()
            .expect("hakari_package is in workspace");
        Some(HakariCargoToml::new_relative(
            self.graph.workspace().root(),
            workspace_path,
        ))
    }

    /// Sets a list of platforms for `hakari` to use.
    ///
    /// By default, `hakari` unifies features that are always enabled across all platforms. If
    /// builds are commonly performed on a few platforms, `hakari` can output platform-specific
    /// instructions for those builds.
    ///
    /// Each platform can have `--cfg` flags and target features. If you don't
    /// know which target features your builds use, pass in
    /// [`TargetFeatures::Unknown`](guppy::platform::TargetFeatures::Unknown).
    ///
    /// This replaces any platforms that were set earlier. Call `set_platforms`
    /// with an empty list to reset to default behavior.
    ///
    /// You can pass in the same triple more than once, with different flags or
    /// target features. For example, if you build for x86_64 Linux both with
    /// and without `--cfg tokio_unstable`, pass in two
    /// `x86_64-unknown-linux-gnu` platforms, one with the flag and one without.
    ///
    /// The two platforms share the `[target.x86_64-unknown-linux-gnu]` section
    /// of the output, where `hakari` puts the features that either one needs.
    /// Cargo reads that section with or without the flag, so a build without
    /// the flag can get features that only builds with it need.
    ///
    /// Hakari assumes that a platform's flags and target features apply to
    /// everything that Cargo builds. But if you pass in `--target` to Cargo, it
    /// builds proc macros, build scripts, and their dependencies without
    /// `RUSTFLAGS`. If you perform such builds, also pass in a platform with
    /// the same triple that describes those builds. It shouldn't have any
    /// flags, and if the first platform has a list of target features, this one
    /// should list the ones that rustc turns on by default.
    ///
    /// Even then, hakari doesn't compare a target that has the flags with a host
    /// that doesn't, so it can miss a dependency that's built differently for
    /// the two.
    ///
    /// In the future, this method may also accept expressions that describe a
    /// set of platforms, such as `cfg(unix)`, using an
    /// [SMT solver](https://en.wikipedia.org/wiki/Satisfiability_modulo_theories).
    ///
    /// Returns a [`PlatformError`], and leaves the builder unchanged, if one of
    /// the platforms is a custom platform, or has an invalid flag or target
    /// feature.
    pub fn set_platforms(
        &mut self,
        platforms: impl IntoIterator<Item = Platform>,
    ) -> Result<&mut Self, PlatformError> {
        let platforms = platforms
            .into_iter()
            .map(|platform| {
                PlatformError::check_platform(&platform)?;
                Ok(Arc::new(platform))
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.platforms = PlatformMap::new(platforms);
        Ok(self)
    }

    /// Returns the configured platforms, in the order in which they were
    /// provided.
    pub fn platforms(&self) -> impl ExactSizeIterator<Item = &Platform> + '_ {
        self.platforms
            .configured()
            .map(|platform| platform.as_ref())
    }

    /// Sets the Cargo resolver version.
    ///
    /// By default, `HakariBuilder` uses [version 2](CargoResolverVersion::V2) of the Cargo
    /// resolver. For more about Cargo resolvers, see the documentation for
    /// [`CargoResolverVersion`](CargoResolverVersion).
    pub fn set_resolver(&mut self, resolver: CargoResolverVersion) -> &mut Self {
        self.resolver = resolver;
        self
    }

    /// Returns the current Cargo resolver version.
    pub fn resolver(&self) -> CargoResolverVersion {
        self.resolver
    }

    /// Pretends that the provided packages don't exist during graph traversals.
    ///
    /// Users may wish to not consider certain packages while figuring out the unified feature set.
    /// Setting this option prevents those packages from being considered.
    ///
    /// Practically, this means that:
    /// * If a workspace package is specified, Cargo build simulations for it will not be run.
    /// * If a third-party package is specified, it will not be present in the output, nor will
    ///   any transitive dependencies or features enabled by it that aren't enabled any other way.
    ///   In other words, any packages excluded during traversal are also [excluded from the final
    ///   output](Self::add_final_excludes).
    ///
    /// Returns an error if any package IDs specified aren't known to the graph.
    pub fn add_traversal_excludes<'b>(
        &mut self,
        excludes: impl IntoIterator<Item = &'b PackageId>,
    ) -> Result<&mut Self, guppy::Error> {
        let traversal_exclude: Vec<&'g PackageId> = excludes
            .into_iter()
            .map(|package_id| Ok(self.graph.metadata(package_id)?.id()))
            .collect::<Result<_, _>>()?;
        self.traversal_excludes.extend(traversal_exclude);
        Ok(self)
    }

    /// Returns the packages currently excluded during graph traversals.
    ///
    /// Also returns the Hakari package if specified. This is because the Hakari package is treated
    /// as excluded while performing unification.
    pub fn traversal_excludes<'b>(&'b self) -> impl Iterator<Item = &'g PackageId> + 'b {
        let excludes = self.make_traversal_excludes();
        excludes.iter()
    }

    /// Returns true if a package ID is currently excluded during traversal.
    ///
    /// Also returns true for the Hakari package if specified. This is because the Hakari package is
    /// treated as excluded by the algorithm.
    ///
    /// Returns an error if this package ID isn't known to the underlying graph.
    pub fn is_traversal_excluded(&self, package_id: &PackageId) -> Result<bool, guppy::Error> {
        self.graph.metadata(package_id)?;

        let excludes = self.make_traversal_excludes();
        Ok(excludes.is_excluded(package_id))
    }

    /// Adds packages to be removed from the final output.
    ///
    /// Unlike [`traversal_excludes`](Self::traversal_excludes), these packages are considered
    /// during traversals, but removed at the end.
    ///
    /// Returns an error if any package IDs specified aren't known to the graph.
    pub fn add_final_excludes<'b>(
        &mut self,
        excludes: impl IntoIterator<Item = &'b PackageId>,
    ) -> Result<&mut Self, guppy::Error> {
        let final_excludes: Vec<&'g PackageId> = excludes
            .into_iter()
            .map(|package_id| Ok(self.graph.metadata(package_id)?.id()))
            .collect::<Result<_, _>>()?;
        self.final_excludes.extend(final_excludes);
        Ok(self)
    }

    /// Returns the packages to be removed from the final output.
    pub fn final_excludes<'b>(&'b self) -> impl Iterator<Item = &'g PackageId> + 'b {
        self.final_excludes.iter().copied()
    }

    /// Returns true if a package ID is currently excluded from the final output.
    ///
    /// Returns an error if this package ID isn't known to the underlying graph.
    pub fn is_final_excluded(&self, package_id: &PackageId) -> Result<bool, guppy::Error> {
        self.graph.metadata(package_id)?;
        Ok(self.final_excludes.contains(package_id))
    }

    /// Returns true if a package ID is excluded from either the traversal or the final output.
    ///
    /// Also returns true for the Hakari package if specified. This is because the Hakari package is
    /// treated as excluded by the algorithm.
    ///
    /// This does not cover [structural excludes](Hakari::structural_excludes).
    ///
    /// Returns an error if this package ID isn't known to the underlying graph.
    #[inline]
    pub fn is_excluded(&self, package_id: &PackageId) -> Result<bool, guppy::Error> {
        Ok(self.is_traversal_excluded(package_id)? || self.is_final_excluded(package_id)?)
    }

    /// Returns true if `package` is a workspace member that hakari manages,
    /// i.e. one that should depend on the hakari package.
    ///
    /// This consists of workspace packages that satisfy all of the following
    /// criteria:
    ///
    /// * Not the hakari package itself.
    /// * Not part of traversal excludes.
    /// * Not part of final excludes.
    ///
    /// Returns false if no hakari package was specified, since nothing is
    /// managed in that case.
    pub(crate) fn is_managed_member(&self, package: &PackageMetadata<'g>) -> bool {
        debug_assert!(
            std::ptr::eq(package.graph(), *self.graph),
            "package is from the same graph as this builder"
        );
        let Some(hakari_package) = self.hakari_package else {
            return false;
        };
        // In verify mode, make_traversal_excludes leaves the hakari package in,
        // so is_excluded alone is not enough here -- we have to check
        // explicitly for the hakari package ID.
        let is_hakari_package = hakari_package.id() == package.id();
        package.in_workspace()
            && !is_hakari_package
            && !self
                .is_excluded(package.id())
                .expect("package is from the same graph as this builder")
    }

    /// Add alternate registries by (name, URL) pairs.
    ///
    /// This is a temporary workaround until [Cargo issue #9052](https://github.com/rust-lang/cargo/issues/9052)
    /// is resolved.
    pub fn add_registries(
        &mut self,
        registries: impl IntoIterator<Item = (impl Into<String>, impl Into<String>)>,
    ) -> &mut Self {
        self.registries
            .extend(registries.into_iter().map(|(name, url)| Registry {
                name: name.into(),
                url: url.into(),
            }));
        self
    }

    /// Whether and how to unify feature sets across target and host platforms.
    ///
    /// This is an advanced feature that most users don't need to set. For more information about
    /// this option, see the documentation for [`UnifyTargetHost`](UnifyTargetHost).
    pub fn set_unify_target_host(&mut self, unify_target_host: UnifyTargetHost) -> &mut Self {
        self.unify_target_host = unify_target_host;
        self
    }

    /// Returns the current value of `unify_target_host`.
    pub fn unify_target_host(&self) -> UnifyTargetHost {
        self.unify_target_host
    }

    /// Whether to unify feature sets for all dependencies.
    ///
    /// By default, Hakari only produces output for dependencies that are built with more
    /// than one feature set. If set to true, Hakari will produce outputs for all dependencies,
    /// including those that don't need to be unified.
    ///
    /// This is rarely needed in production, and is most useful for testing and debugging scenarios.
    pub fn set_output_single_feature(&mut self, output_single_feature: bool) -> &mut Self {
        self.output_single_feature = output_single_feature;
        self
    }

    /// Returns the current value of `output_single_feature`.
    pub fn output_single_feature(&self) -> bool {
        self.output_single_feature
    }

    /// Version of hakari data to output.
    ///
    /// For more, see the documentation for [`DepFormatVersion`](DepFormatVersion).
    pub fn set_dep_format_version(&mut self, dep_format_version: DepFormatVersion) -> &mut Self {
        self.dep_format_version = dep_format_version;
        self
    }

    /// Returns the current value of `dep_format_version`.
    pub fn dep_format_version(&self) -> DepFormatVersion {
        self.dep_format_version
    }

    /// Kind of `workspace-hack = ...` lines to output.
    ///
    /// For more, see the documentation for [`WorkspaceHackLineStyle`].
    pub fn set_workspace_hack_line_style(
        &mut self,
        line_style: WorkspaceHackLineStyle,
    ) -> &mut Self {
        self.workspace_hack_line_style = line_style;
        self
    }

    /// Returns the current value of `workspace_hack_line_style`.
    pub fn workspace_hack_line_style(&self) -> WorkspaceHackLineStyle {
        self.workspace_hack_line_style
    }

    /// Computes the `Hakari` for this builder.
    pub fn compute(self) -> Hakari<'g> {
        Hakari::build(self)
    }

    // ---
    // Helper methods
    // ---

    #[cfg(feature = "cli-support")]
    pub(crate) fn traversal_excludes_only<'b>(
        &'b self,
    ) -> impl Iterator<Item = &'g PackageId> + 'b {
        self.traversal_excludes.iter().copied()
    }

    fn make_traversal_excludes<'b>(&'b self) -> TraversalExcludes<'g, 'b> {
        let hakari_package = if self.verify_mode {
            None
        } else {
            self.hakari_package.map(|package| package.id())
        };

        TraversalExcludes {
            excludes: &self.traversal_excludes,
            hakari_package,
        }
    }

    pub(crate) fn make_structural_excludes(&self) -> StructuralExcludes<'g> {
        let cycle_forming = match &self.hakari_package {
            Some(hakari_package) => {
                let roots = std::iter::once(hakari_package.id()).chain(
                    self.graph
                        .workspace()
                        .iter()
                        .filter(|member| self.is_managed_member(member))
                        .map(|member| member.id()),
                );
                self.graph
                    .query_reverse(roots)
                    .expect("roots are package IDs from this graph")
                    .resolve_with_fn(|_, link| !link.dev_only())
                    // The direction of the package IDs here doesn't matter since we
                    // collect into a set anyway.
                    .packages(DependencyDirection::Reverse)
                    .filter(|package| !package.in_workspace())
                    .map(|package| package.id())
                    .collect()
            }
            None => BTreeSet::new(),
        };

        StructuralExcludes { cycle_forming }
    }

    /// Returns the options that are shared by all the builds hakari simulates
    /// on this input platform.
    fn make_cargo_options(&self, input: InputPlatform) -> CargoOptions<'_> {
        let mut cargo_options = CargoOptions::new();
        cargo_options
            .set_resolver(self.resolver)
            .set_platform(self.platforms.platform_spec(input));
        cargo_options
    }

    fn make_features_only<'b>(&'b self) -> FeatureSet<'g> {
        if self.verify_mode {
            match &self.hakari_package {
                Some(package) => package.to_package_set(),
                None => self.graph.resolve_none(),
            }
            .to_feature_set(StandardFeatures::Default)
        } else {
            self.graph.feature_graph().resolve_none()
        }
    }
}

#[cfg(feature = "cli-support")]
mod summaries {
    use super::*;
    use crate::summaries::{FromSummaryError, HakariBuilderSummary};

    impl<'g> HakariBuilder<'g> {
        /// Constructs a `HakariBuilder` from a `PackageGraph` and a serialized summary.
        ///
        /// Requires the `cli-support` feature to be enabled.
        ///
        /// Returns an error if the summary references a package that's not present, or if there was
        /// some other issue while creating a `HakariBuilder` from the summary.
        pub fn from_summary(
            graph: &'g PackageGraph,
            summary: &HakariBuilderSummary,
        ) -> Result<Self, FromSummaryError> {
            let hakari_package = summary
                .hakari_package
                .as_ref()
                .map(|name| graph.workspace().member_by_name(name))
                .transpose()?;
            let platforms = summary
                .platforms
                .iter()
                .map(|platform_summary| {
                    PlatformError::check_summary(platform_summary)?;
                    let platform = platform_summary.to_platform().map_err(|err| {
                        guppy::Error::TargetSpecError(
                            "resolving hakari config or summary".to_owned(),
                            err,
                        )
                    })?;
                    Ok(Arc::new(platform))
                })
                .collect::<Result<Vec<_>, FromSummaryError>>()?;
            let platforms = PlatformMap::new(platforms);

            let registries: BiHashMap<_, ahash::RandomState> = summary
                .registries
                .iter()
                .map(|(name, url)| Registry {
                    name: name.clone(),
                    url: url.clone(),
                })
                .collect();

            let traversal_excludes = summary
                .traversal_excludes
                .to_package_set_registry(
                    graph,
                    |name| registries.get1(name).map(|registry| registry.url.as_str()),
                    "resolving hakari traversal-excludes",
                )?
                .package_ids(DependencyDirection::Forward)
                .collect();
            let final_excludes = summary
                .final_excludes
                .to_package_set_registry(
                    graph,
                    |name| registries.get1(name).map(|registry| registry.url.as_str()),
                    "resolving hakari final-excludes",
                )?
                .package_ids(DependencyDirection::Forward)
                .collect();

            Ok(Self {
                graph: DebugIgnore(graph),
                hakari_package,
                resolver: summary.resolver,
                verify_mode: false,
                unify_target_host: summary.unify_target_host,
                output_single_feature: summary.output_single_feature,
                dep_format_version: summary.dep_format_version,
                workspace_hack_line_style: summary.workspace_hack_line_style,
                platforms,
                registries,
                traversal_excludes,
                final_excludes,
            })
        }
    }
}

/// Whether to unify feature sets for a given dependency across target and host platforms.
///
/// Consider a dependency that is built as both normally (on the target platform) and in a build
/// script or proc macro. The normal dependency is considered to be built on the *target platform*,
/// and is represented in the `[dependencies]` section in the generated `Cargo.toml`.
/// The build dependency is built on the *host platform*, represented in the `[build-dependencies]`
/// section.
///
/// Now consider that the target and host platforms need two different sets of features:
///
/// ```toml
/// ## feature set on target platform
/// [dependencies]
/// my-dep = { version = "1.0", features = ["a", "b"] }
///
/// ## feature set on host platform
/// [build-dependencies]
/// my-dep = { version = "1.0", features = ["b", "c"] }
/// ```
///
/// Should hakari unify the feature sets across the `[dependencies]` and `[build-dependencies]`
/// feature sets?
///
/// Call `HakariBuilder::set_unify_target_host` to configure this option.
#[derive(Copy, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
#[cfg_attr(feature = "proptest1", derive(proptest_derive::Arbitrary))]
#[cfg_attr(feature = "cli-support", derive(serde::Serialize, serde::Deserialize))]
#[cfg_attr(feature = "cli-support", serde(rename_all = "kebab-case"))]
#[non_exhaustive]
pub enum UnifyTargetHost {
    /// Perform no unification across the target and host feature sets.
    ///
    /// This is the most conservative option, but it means that some dependencies may be built with
    /// two different sets of features. In this mode, Hakari will likely be significantly less
    /// efficient.
    ///
    /// With this option, [`verify`](HakariBuilder::verify) allows a dependency
    /// to have one set of features for the target, and a different one for the
    /// host. The exception is version 1 of the Cargo resolver. It turns on
    /// features for the target and the host together, so `verify` still
    /// requires the two sets to be the same.
    None,

    /// Automatically choose between the [`UnifyIfBoth`](Self::UnifyIfBoth) and the
    /// [`ReplicateTargetOnHost`](Self::ReplicateTargetOnHost) options:
    /// * If the workspace contains proc macros, or crates that are build dependencies of other
    ///   crates, choose the `ReplicateTargetOnHost` strategy.
    /// * Otherwise, choose the `UnifyIfBoth` strategy.
    ///
    /// This is the default behavior.
    Auto,

    /// Perform unification across target and host feature sets, but only if a dependency is built
    /// on both the target and the host.
    ///
    /// This is useful if cross-compilations are uncommon and one wishes to avoid the same package
    /// being built two different ways: once for the target and once for the host.
    UnifyIfBoth,

    /// Perform unification across target and host feature sets, and also replicate all target-only
    /// lines to the host.
    ///
    /// This is most useful if some workspace packages are proc macros or build dependencies
    /// used by other packages.
    ReplicateTargetOnHost,
}

/// The default for `UnifyTargetHost`: automatically choose unification strategy based on the
/// workspace.
impl Default for UnifyTargetHost {
    #[inline]
    fn default() -> Self {
        UnifyTargetHost::Auto
    }
}

/// Format version for hakari.
///
/// Older versions are kept around for backwards compatibility.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
#[cfg_attr(feature = "cli-support", derive(serde::Deserialize, serde::Serialize))]
#[cfg_attr(feature = "proptest1", derive(proptest_derive::Arbitrary))]
#[non_exhaustive]
#[derive(Default)]
pub enum DepFormatVersion {
    /// `workspace-hack = { path = ...}`. (Note the lack of a trailing space.)
    ///
    /// This was used until `cargo hakari 0.9.6`.
    #[cfg_attr(feature = "cli-support", serde(rename = "1"))]
    #[default]
    V1,

    /// `workspace-hack = { version = "0.1", path = ... }`. This was introduced in
    /// `cargo hakari 0.9.8`.
    #[cfg_attr(feature = "cli-support", serde(rename = "2"))]
    V2,

    /// Elides build metadata. This was introduced in `cargo hakari 0.9.18`.
    #[cfg_attr(feature = "cli-support", serde(rename = "3"))]
    V3,

    /// Sorts dependency names alphabetically. This was introduced in `cargo hakari 0.9.22`.
    ///
    /// (Dependency names were usually produced in sorted order before V4, but there are
    /// some edge cases where they weren't: see [issue
    /// #65](https://github.com/guppy-rs/guppy/issues/65).
    #[cfg_attr(feature = "cli-support", serde(rename = "4"))]
    V4,
}

impl DepFormatVersion {
    /// Returns the highest format version supported by this version of `cargo hakari`.
    #[inline]
    pub fn latest() -> Self {
        DepFormatVersion::V4
    }
}

impl fmt::Display for DepFormatVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            DepFormatVersion::V1 => write!(f, "1"),
            DepFormatVersion::V2 => write!(f, "2"),
            DepFormatVersion::V3 => write!(f, "3"),
            DepFormatVersion::V4 => write!(f, "4"),
        }
    }
}

/// Style of `workspace-hack = ...` lines to output.
#[derive(Copy, Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
#[cfg_attr(feature = "cli-support", derive(serde::Deserialize, serde::Serialize))]
#[cfg_attr(feature = "cli-support", serde(rename_all = "kebab-case"))]
#[cfg_attr(feature = "proptest1", derive(proptest_derive::Arbitrary))]
#[non_exhaustive]
#[derive(Default)]
pub enum WorkspaceHackLineStyle {
    /// `workspace-hack = { version = "0.1", path = ... }`.
    #[default]
    Full,

    /// `workspace-hack = { version = "0.1" }`.
    VersionOnly,

    /// `workspace-hack.workspace = true`
    WorkspaceDotted,
}

/// A key representing a platform and host/target. Returned by `Hakari`.
#[derive(Copy, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct OutputKey {
    /// The output platform for this key, or `Always` if the computation was
    /// done in a platform-independent manner.
    ///
    /// There is one output platform per distinct triple. To obtain the triple,
    /// use [`Hakari::output_triple`].
    pub platform: OutputPlatform,

    /// The build platform: target or host.
    pub build_platform: BuildPlatform,
}

/// The result of a Hakari computation.
///
/// This contains all the data required to generate a workspace package.
///
/// Produced by [`HakariBuilder::compute`](HakariBuilder::compute).
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct Hakari<'g> {
    pub(crate) builder: HakariBuilder<'g>,

    /// The map built by Hakari of dependencies that need to be unified.
    ///
    /// This map is used to construct the TOML output. Public access is provided in case some
    /// post-processing needs to be done.
    pub output_map: OutputMap<'g>,

    /// The complete map of dependency build results built by Hakari.
    ///
    /// The map does not include workspace packages or the packages reported by
    /// [`structural_excludes`](Self::structural_excludes).
    ///
    /// This map is not used to generate the TOML output.
    pub computed_map: ComputedMap<'g>,

    structural_excludes: StructuralExcludes<'g>,
}

impl<'g> Hakari<'g> {
    /// Returns the `HakariBuilder` used to create this instance.
    pub fn builder(&self) -> &HakariBuilder<'g> {
        &self.builder
    }

    /// Returns the platform that an index in this instance's `computed_map`
    /// refers to. The index is expected to have come from this instance.
    ///
    /// Returns `None` if the index is out of range.
    pub fn input_platform(&self, idx: InputPlatformIdx) -> Option<&Platform> {
        self.builder
            .platforms
            .input_platform(idx)
            .map(|platform| platform.as_ref())
    }

    /// Returns the target triple that an index in this instance's `output_map`
    /// refers to. The index is expected to have come from this instance.
    ///
    /// Returns `None` if the index is out of range.
    pub fn output_triple(&self, idx: OutputPlatformIdx) -> Option<&str> {
        self.builder.platforms.output_triple(idx)
    }

    /// Returns the *structural excludes*: third-party packages that depend on
    /// the Hakari package, or on a workspace member that Hakari manages,
    /// directly or transitively through normal or build dependencies.
    ///
    /// Unlike traversal and final excludes, which come from configuration,
    /// structural excludes are determined by the shape of the dependency graph
    /// and can't be configured away.
    ///
    /// These packages are never added to the Hakari package, because doing so
    /// would form a dependency cycle (assuming the `manage-deps` command says
    /// the workspace is up-to-date). This typically happens when a workspace
    /// member is also published on a registry such as crates.io, and a
    /// `[patch]` directive redirects the published version's Hakari dependency
    /// back into the workspace.
    ///
    /// * Dev-only dependencies are not followed, because Cargo permits cycles
    ///   through them.
    /// * Target-specific dependencies are followed, no matter which platforms
    ///   this builder is configured with, because Cargo rejects these cycles
    ///   even on platforms where the dependency isn't enabled.
    ///
    /// Unlike [`traversal_excludes`](HakariBuilder::traversal_excludes), these packages
    /// are still considered while simulating builds, so their own dependencies
    /// are unified as usual.
    ///
    /// Returns an empty iterator if the builder had no Hakari package
    /// specified.
    pub fn structural_excludes(&self) -> impl Iterator<Item = &'g PackageId> + '_ {
        self.structural_excludes.cycle_forming.iter().copied()
    }

    /// Returns true if `package_id` is one of the
    /// [`structural_excludes`](Self::structural_excludes).
    ///
    /// Note that this returns `Ok(false)` for workspace members, even though
    /// those are structurally excluded as well.
    ///
    /// Returns an error if this package ID isn't known to the underlying graph.
    pub fn is_structural_excluded(&self, package_id: &PackageId) -> Result<bool, guppy::Error> {
        self.builder.graph().metadata(package_id)?;
        Ok(self.structural_excludes.cycle_forming.contains(package_id))
    }

    /// Reads the existing TOML file for the Hakari package from disk, returning a
    /// `HakariCargoToml`.
    ///
    /// This can be used with [`to_toml_string`](Self::to_toml_string) to manage the contents of
    /// the given TOML file on disk.
    ///
    /// Returns an error if there was an issue reading the TOML file from disk, or `None` if
    /// the builder's [`hakari_package`](HakariBuilder::hakari_package) is `None`.
    pub fn read_toml(&self) -> Option<Result<HakariCargoToml, CargoTomlError>> {
        self.builder.read_toml()
    }

    /// Writes `[dependencies]` and other `Cargo.toml` lines to the given `fmt::Write` instance.
    ///
    /// `&mut String` and `fmt::Formatter` both implement `fmt::Write`.
    pub fn write_toml(
        &self,
        options: &HakariOutputOptions,
        out: impl fmt::Write,
    ) -> Result<(), TomlOutError> {
        write_toml(
            &self.builder,
            &self.output_map,
            options,
            self.builder.dep_format_version,
            out,
        )
    }

    /// Returns a map of dependency names as present in the workspace-hack's `Cargo.toml` to their
    /// corresponding [`PackageMetadata`].
    ///
    /// Packages which have one version are present as their original names, while packages with
    /// more than one version have a hash appended to them. The map is ordered by name.
    pub fn toml_name_map(&self) -> IdOrdMap<TomlNameEntry<'g>> {
        toml_name_map(&self.output_map, self.builder.dep_format_version)
    }

    /// Returns a `HakariExplain`, which can be used to print out why a specific package is
    /// in the workspace-hack's `Cargo.toml`.
    ///
    /// Returns an error if the package ID was not found in the output.
    pub fn explain(
        &self,
        package_id: &'g PackageId,
    ) -> Result<HakariExplain<'g, '_>, guppy::Error> {
        HakariExplain::new(self, package_id)
    }

    /// A convenience method around `write_toml` that returns a new string with `Cargo.toml` lines.
    ///
    /// The returned string is guaranteed to be valid TOML, and can be provided to
    /// a [`HakariCargoToml`](crate::HakariCargoToml) obtained from [`read_toml`](Self::read_toml).
    pub fn to_toml_string(&self, options: &HakariOutputOptions) -> Result<String, TomlOutError> {
        let mut out = String::new();
        self.write_toml(options, &mut out)?;
        Ok(out)
    }

    // ---
    // Helper methods
    // ---

    fn build(builder: HakariBuilder<'g>) -> Self {
        let graph = *builder.graph;
        let mut computed_map_build = ComputedMapBuild::new(&builder);

        let unify_target_host = builder.unify_target_host.to_impl(graph);

        // Collect all the dependencies that need to be unified, by platform and build type.
        let mut map_build = OutputMapBuild::new(&builder);
        map_build.insert_all(computed_map_build.iter(), unify_target_host);

        if !builder.output_single_feature {
            // Adding packages might cause different feature sets for some dependencies. Simulate
            // further builds with the given target and host features, and use that to add in any
            // extra features that need to be considered.
            loop {
                let add_extra = computed_map_build.record_simulated_builds(&map_build);
                if add_extra.is_empty() {
                    break;
                }

                map_build.insert_all(
                    add_extra.iter().map(|&(input, dep_id)| {
                        let v = computed_map_build
                            .get(input, dep_id)
                            .expect("full value should be present");
                        (input, dep_id, v)
                    }),
                    unify_target_host,
                );
            }
        }

        let ComputedMapBuild {
            structural_excludes,
            computed_map,
            ..
        } = computed_map_build;
        let output_map = map_build.finish();

        Self {
            builder,
            output_map,
            computed_map,
            structural_excludes,
        }
    }
}

/// The map used by Hakari to generate output TOML.
///
/// This is a two-level `BTreeMap`, where:
/// * the top-level keys are [`OutputKey`](OutputKey) instances.
/// * the inner map is keyed by dependency [`PackageId`](PackageId) instances, and the values are
///   the corresponding [`PackageMetadata`](PackageMetadata) for this dependency, and the set of
///   features enabled for this package.
///
/// This is an alias for the type of [`Hakari::output_map`](Hakari::output_map).
pub type OutputMap<'g> =
    BTreeMap<OutputKey, BTreeMap<&'g PackageId, (PackageMetadata<'g>, BTreeSet<&'g str>)>>;

/// The map of all build results computed by Hakari.
///
/// The keys are the input platform and the dependency's package ID, and the
/// values are [`ComputedValue`](ComputedValue) instances that represent the
/// different feature sets this dependency is built with on both the host and
/// target platforms.
///
/// The platform is `Always` for the platform-independent computation. Otherwise,
/// use `Hakari::input_platform` to get the platform.
///
/// The values that are most interesting are the ones where maps have two elements or more: they
/// indicate dependencies with features that need to be unified.
///
/// This is an alias for the type of [`Hakari::computed_map`](Hakari::computed_map).
pub type ComputedMap<'g> = BTreeMap<(InputPlatform, &'g PackageId), ComputedValue<'g>>;

/// The values of a [`ComputedMap`](ComputedMap).
///
/// This represents a pair of `ComputedInnerMap` instances: one for the target platform and one for
/// the host. For more about the values, see the documentation for
/// [`ComputedInnerMap`](ComputedInnerMap).
#[derive(Clone, Debug, Default)]
pub struct ComputedValue<'g> {
    /// The feature sets built on the target platform.
    pub target_inner: ComputedInnerMap<'g>,

    /// The feature sets built on the host platform.
    pub host_inner: ComputedInnerMap<'g>,
}

/// A target map or a host map in a [`ComputedValue`](ComputedValue).
///
/// * The keys are sets of feature names (or empty for no features).
/// * The values are [`ComputedInnerValue`] instances.
pub type ComputedInnerMap<'g> = BTreeMap<BTreeSet<&'g str>, ComputedInnerValue<'g>>;

/// The values of [`ComputedInnerMap`].
#[derive(Clone, Debug, Default)]
pub struct ComputedInnerValue<'g> {
    /// The workspace packages, selected features, and include dev that cause the key in
    /// `ComputedMap` to be built with the feature set that forms the key of `ComputedInnerMap`.
    /// They are not defined to be in any particular order.
    pub workspace_packages: Vec<(PackageMetadata<'g>, StandardFeatures, bool)>,

    /// Whether at least one post-computation fixup was performed with this feature set.
    pub fixed_up: bool,
}

impl<'g> ComputedInnerValue<'g> {
    fn extend(&mut self, other: ComputedInnerValue<'g>) {
        self.workspace_packages.extend(other.workspace_packages);
        self.fixed_up |= other.fixed_up;
    }

    #[inline]
    fn push(
        &mut self,
        package: PackageMetadata<'g>,
        features: StandardFeatures,
        include_dev: bool,
    ) {
        self.workspace_packages
            .push((package, features, include_dev));
    }
}

#[derive(Debug)]
struct TraversalExcludes<'g, 'b> {
    excludes: &'b HashSet<&'g PackageId>,
    hakari_package: Option<&'g PackageId>,
}

impl<'g, 'b> TraversalExcludes<'g, 'b> {
    fn iter(&self) -> impl Iterator<Item = &'g PackageId> + 'b + use<'g, 'b> {
        self.excludes.iter().copied().chain(self.hakari_package)
    }

    fn is_excluded(&self, package_id: &PackageId) -> bool {
        self.hakari_package == Some(package_id) || self.excludes.contains(package_id)
    }
}

/// Packages that can never be unified into the Hakari package, regardless of
/// configuration.
///
/// For the definition, and how these differ from [`TraversalExcludes`], see
/// [`Hakari::structural_excludes`].
#[derive(Clone, Debug)]
pub(crate) struct StructuralExcludes<'g> {
    /// The third-party packages reported by [`Hakari::structural_excludes`].
    ///
    /// Workspace packages (including the Hakari package itself) are never in
    /// this set; [`Self::never_unified`] handles them.
    pub(crate) cycle_forming: BTreeSet<&'g PackageId>,
}

impl<'g> StructuralExcludes<'g> {
    /// Returns true if `package` must never be unified into the Hakari
    /// package: it is a workspace package (Hakari only unifies third-party
    /// dependencies), or a member of [`Self::cycle_forming`].
    fn never_unified(&self, package: &PackageMetadata<'g>) -> bool {
        package.in_workspace() || self.cycle_forming.contains(package.id())
    }
}

/// Intermediate build state used by Hakari.
#[derive(Debug)]
struct ComputedMapBuild<'g, 'b> {
    traversal_excludes: TraversalExcludes<'g, 'b>,
    structural_excludes: StructuralExcludes<'g>,
    computed_map: ComputedMap<'g>,
}

impl<'g, 'b> ComputedMapBuild<'g, 'b> {
    fn new(builder: &'b HakariBuilder<'g>) -> Self {
        // This was just None or All for a bit under the theory that feature sets are additive only,
        // but unfortunately we cannot exploit this property because it doesn't account for the fact
        // that some dependencies might not be built *at all*, under certain feature combinations.
        //
        // That's also why we simulate builds with and without dev-only dependencies in all cases.
        //
        // For example, for:
        //
        // ```toml
        // [dependencies]
        // dep = { version = "1", optional = true }
        //
        // [dev-dependencies]
        // dep = { version = "1", optional = true, features = ["dev-feature"] }
        //
        // [features]
        // default = ["dep"]
        // extra = ["dep/extra", "dep/dev-feature"]
        // ```
        //
        // | feature set | include dev | dep status         |
        // | ----------- | ----------- | ------------------ |
        // | none        | no          | not built          |
        // | none        | yes         | not built          |
        // | default     | no          | no features        |
        // | default     | yes         | dev-feature        |
        // | all         | no          | extra, dev-feature |
        // | all         | yes         | extra, dev-feature |
        //
        // (And there's further complexity possible with transitive deps as well.)
        let features_include_dev = [
            (StandardFeatures::None, false),
            (StandardFeatures::None, true),
            (StandardFeatures::Default, false),
            (StandardFeatures::Default, true),
            (StandardFeatures::All, false),
            (StandardFeatures::All, true),
        ];

        // Features for the "always" platform spec.
        let always_features = features_include_dev
            .iter()
            .map(|&(features, include_dev)| (InputPlatform::Always, features, include_dev));

        // Features for specified platforms.
        let specified_features =
            features_include_dev
                .iter()
                .flat_map(|&(features, include_dev)| {
                    builder
                        .platforms
                        .inputs()
                        .map(move |idx| (InputPlatform::Platform(idx), features, include_dev))
                });
        let platforms_features: Vec<_> = always_features.chain(specified_features).collect();

        let workspace = builder.graph.workspace();
        let traversal_excludes = builder.make_traversal_excludes();
        let structural_excludes = builder.make_structural_excludes();
        let features_only = builder.make_features_only();
        let traversal_excludes_ref = &traversal_excludes;
        let structural_excludes_ref = &structural_excludes;
        let features_only_ref = &features_only;

        let computed_map: ComputedMap<'g> = platforms_features
            .into_par_iter()
            // The cargo_set computation in the inner iterator is the most expensive part of the
            // process, so use flat_map instead of flat_map_iter.
            .flat_map(|(input, feature_filter, include_dev)| {
                let mut cargo_options = builder.make_cargo_options(input);
                cargo_options
                    .set_include_dev(include_dev)
                    .add_omitted_packages(traversal_excludes.iter());

                workspace.par_iter().map(move |workspace_package| {
                    if traversal_excludes_ref.is_excluded(workspace_package.id()) {
                        // Skip this package since it was excluded during traversal.
                        return BTreeMap::new();
                    }

                    let initials = workspace_package
                        .to_package_set()
                        .to_feature_set(feature_filter);
                    let cargo_set =
                        CargoSet::new(initials, features_only_ref.clone(), &cargo_options)
                            .expect("cargo resolution should succeed");

                    let all_features = cargo_set.all_features();

                    let values = all_features.iter().flat_map(|&(build_platform, features)| {
                        features
                            .packages_with_features(DependencyDirection::Forward)
                            .filter_map(move |feature_list| {
                                let dep = feature_list.package();
                                if structural_excludes_ref.never_unified(dep) {
                                    return None;
                                }

                                let features: BTreeSet<&'g str> =
                                    feature_list.named_features().collect();
                                Some((
                                    input,
                                    build_platform,
                                    dep.id(),
                                    features,
                                    workspace_package,
                                    feature_filter,
                                    include_dev,
                                ))
                            })
                    });

                    let mut map = ComputedMap::new();
                    for (
                        input,
                        build_platform,
                        package_id,
                        features,
                        package,
                        feature_filter,
                        include_dev,
                    ) in values
                    {
                        // Accumulate the features and package for each key.
                        map.entry((input, package_id)).or_default().insert(
                            build_platform,
                            features,
                            package,
                            feature_filter,
                            include_dev,
                        );
                    }

                    map
                })
            })
            .reduce(ComputedMap::new, |mut acc, map| {
                // Accumulate across all threads.
                for (k, v) in map {
                    acc.entry(k).or_default().merge(v);
                }
                acc
            });

        Self {
            traversal_excludes,
            structural_excludes,
            computed_map,
        }
    }

    /// Simulates the builds from `map_build.builds_to_simulate`, and records in
    /// `self.computed_map` any new feature sets that dependencies are built
    /// with.
    ///
    /// Skips the dependencies that `map_build.is_settled` returns true for.
    /// Returns an input platform and package ID for each dependency that got a
    /// new feature set, so that the caller can add lines to `map_build`. New
    /// lines can change what Cargo builds, so the caller calls this again until
    /// it returns nothing.
    fn record_simulated_builds(
        &mut self,
        map_build: &OutputMapBuild<'g, '_>,
    ) -> HashSet<(InputPlatform, &'g PackageId)> {
        let mut add_extra = HashSet::new();
        for build in map_build.builds_to_simulate() {
            let input = build.input;
            // Check the features for the simulated build to see if any further dependencies were
            // built with a different result and weren't included in the hakari map originally.
            for ((build_platform, dep_id), features) in self.simulate(map_build.builder, build) {
                // This is "get or insert" because we could be adding whole new dependencies here
                // rather than just new features to existing dependencies.
                let v_mut = self.get_or_insert_mut(input, dep_id);

                // Skip dependencies that the output already covers.
                if map_build.is_settled(input, build_platform, dep_id, &features) {
                    continue;
                }

                let already_present = v_mut.contains(build_platform, &features);
                if !already_present {
                    // The feature list added by this dependency is non-unique.
                    v_mut.mark_fixed_up(build_platform, features);
                    add_extra.insert((input, dep_id));
                }
            }
        }
        add_extra
    }

    /// Simulates building the lines in `build`, and returns the features that
    /// each third-party package is built with, separately for the target and
    /// the host.
    ///
    /// We resolve the `[dependencies]` lines and the `[build-dependencies]`
    /// lines separately, and take the union of the results. The union matters
    /// because both kinds of lines can cause the same package to be built for
    /// the host. For example, say that a `[dependencies]` line pulls in a proc
    /// macro that depends on `syn` with `full`, and a `[build-dependencies]`
    /// line lists `syn` with `visit`. Cargo builds `syn` once for the host,
    /// with both `full` and `visit`.
    ///
    /// There's a known bug with versions 2 and 3 of the resolver: resolving the
    /// two kinds of lines separately can miss features that Cargo turns on. For
    /// example, say that `x` is built for the host, and has these features:
    ///
    /// * `p = ["dep:leaf"]`, turned on because of a `[dependencies]` line.
    /// * `q = ["leaf?/r"]`, turned on because of a `[build-dependencies]` line.
    ///
    /// Cargo sees `p` and `q` together, so it builds `leaf` with `r`. When we
    /// resolve the `[dependencies]` lines, only `p` is on, so `leaf` is built
    /// without `r`. When we resolve the `[build-dependencies]` lines, only `q`
    /// is on, so `leaf` isn't built at all.
    ///
    /// Hakari sees `leaf` without `r` as a second way to build `leaf`, so it
    /// can add a line for `leaf` that isn't needed. The extra line is harmless.
    /// In theory, this bug could also make hakari miss a line that is needed.
    /// To fix it, guppy would have to support resolving both kinds of lines
    /// together.
    fn simulate(
        &self,
        builder: &HakariBuilder<'g>,
        build: SimulatedBuild<'g>,
    ) -> BTreeMap<(BuildPlatform, &'g PackageId), BTreeSet<&'g str>> {
        let mut built: BTreeMap<_, BTreeSet<_>> = BTreeMap::new();
        for (initials_build_platform, features) in build.features {
            let initials_platform = match initials_build_platform {
                BuildPlatform::Target => InitialsPlatform::Standard,
                BuildPlatform::Host => InitialsPlatform::Host,
            };

            let mut cargo_opts = builder.make_cargo_options(build.input);
            // Third-party dependencies are built without including dev.
            cargo_opts
                .set_include_dev(false)
                .set_initials_platform(initials_platform)
                .add_omitted_packages(self.traversal_excludes.iter());
            let cargo_set = CargoSet::new(features, build.features_only.clone(), &cargo_opts)
                .expect("CargoSet processed successfully");

            for &(build_platform, feature_set) in cargo_set.all_features().iter() {
                for feature_list in feature_set.packages_with_features(DependencyDirection::Forward)
                {
                    let dep = feature_list.package();
                    if self.structural_excludes.never_unified(dep) {
                        continue;
                    }
                    built
                        .entry((build_platform, dep.id()))
                        .or_default()
                        .extend(feature_list.named_features());
                }
            }
        }
        built
    }

    fn get(&self, input: InputPlatform, package_id: &'g PackageId) -> Option<&ComputedValue<'g>> {
        self.computed_map.get(&(input, package_id))
    }

    fn get_or_insert_mut(
        &mut self,
        input: InputPlatform,
        package_id: &'g PackageId,
    ) -> &mut ComputedValue<'g> {
        self.computed_map.entry((input, package_id)).or_default()
    }

    fn iter<'a>(
        &'a self,
    ) -> impl Iterator<Item = (InputPlatform, &'g PackageId, &'a ComputedValue<'g>)> + 'a {
        self.computed_map
            .iter()
            .map(move |(&(input, package_id), v)| (input, package_id, v))
    }
}

impl<'g> ComputedValue<'g> {
    /// Returns both the inner maps along with the build platforms they represent.
    pub fn inner_maps(&self) -> [(BuildPlatform, &ComputedInnerMap<'g>); 2] {
        [
            (BuildPlatform::Target, &self.target_inner),
            (BuildPlatform::Host, &self.host_inner),
        ]
    }

    /// Converts `self` into [`ComputedInnerMap`] instances, along with the build platforms they
    /// represent.
    pub fn into_inner_maps(self) -> [(BuildPlatform, ComputedInnerMap<'g>); 2] {
        [
            (BuildPlatform::Target, self.target_inner),
            (BuildPlatform::Host, self.host_inner),
        ]
    }

    /// Returns a reference to the inner map corresponding to the given build platform.
    pub fn get_inner(&self, build_platform: BuildPlatform) -> &ComputedInnerMap<'g> {
        match build_platform {
            BuildPlatform::Target => &self.target_inner,
            BuildPlatform::Host => &self.host_inner,
        }
    }

    /// Returns a mutable reference to the inner map corresponding to the given build platform.
    pub fn get_inner_mut(&mut self, build_platform: BuildPlatform) -> &mut ComputedInnerMap<'g> {
        match build_platform {
            BuildPlatform::Target => &mut self.target_inner,
            BuildPlatform::Host => &mut self.host_inner,
        }
    }

    /// Adds all the instances in `other` to `self`.
    fn merge(&mut self, other: ComputedValue<'g>) {
        for (features, details) in other.target_inner {
            self.target_inner
                .entry(features)
                .or_default()
                .extend(details);
        }
        for (features, details) in other.host_inner {
            self.host_inner.entry(features).or_default().extend(details);
        }
    }

    fn contains(&mut self, build_platform: BuildPlatform, features: &BTreeSet<&'g str>) -> bool {
        self.get_inner(build_platform).contains_key(features)
    }

    fn insert(
        &mut self,
        build_platform: BuildPlatform,
        features: BTreeSet<&'g str>,
        package: PackageMetadata<'g>,
        feature_filter: StandardFeatures,
        include_dev: bool,
    ) {
        self.get_inner_mut(build_platform)
            .entry(features)
            .or_default()
            .push(package, feature_filter, include_dev);
    }

    fn mark_fixed_up(&mut self, build_platform: BuildPlatform, features: BTreeSet<&'g str>) {
        self.get_inner_mut(build_platform)
            .entry(features)
            .or_default()
            .fixed_up = true;
    }

    fn describe<'a>(&'a self) -> ValueDescribe<'g, 'a> {
        match (self.target_inner.len(), self.host_inner.len()) {
            (0, 0) => ValueDescribe::None,
            (0, 1) => ValueDescribe::SingleHost(&self.host_inner),
            (1, 0) => ValueDescribe::SingleTarget(&self.target_inner),
            (1, 1) => {
                let target_features = self.target_inner.keys().next().expect("1 element");
                let host_features = self.host_inner.keys().next().expect("1 element");
                if target_features == host_features {
                    ValueDescribe::SingleMatchingBoth {
                        target_inner: &self.target_inner,
                        host_inner: &self.host_inner,
                    }
                } else {
                    ValueDescribe::SingleNonMatchingBoth {
                        target_inner: &self.target_inner,
                        host_inner: &self.host_inner,
                    }
                }
            }
            (_m, 0) => ValueDescribe::MultiTarget(&self.target_inner),
            (_m, 1) => ValueDescribe::MultiTargetSingleHost {
                target_inner: &self.target_inner,
                host_inner: &self.host_inner,
            },
            (0, _n) => ValueDescribe::MultiHost(&self.host_inner),
            (1, _n) => ValueDescribe::MultiHostSingleTarget {
                target_inner: &self.target_inner,
                host_inner: &self.host_inner,
            },
            (_m, _n) => ValueDescribe::MultiBoth {
                target_inner: &self.target_inner,
                host_inner: &self.host_inner,
            },
        }
    }
}

#[derive(Copy, Clone, Debug)]
enum ValueDescribe<'g, 'a> {
    None,
    SingleTarget(&'a ComputedInnerMap<'g>),
    SingleHost(&'a ComputedInnerMap<'g>),
    MultiTarget(&'a ComputedInnerMap<'g>),
    MultiHost(&'a ComputedInnerMap<'g>),
    SingleMatchingBoth {
        target_inner: &'a ComputedInnerMap<'g>,
        host_inner: &'a ComputedInnerMap<'g>,
    },
    SingleNonMatchingBoth {
        target_inner: &'a ComputedInnerMap<'g>,
        host_inner: &'a ComputedInnerMap<'g>,
    },
    MultiTargetSingleHost {
        target_inner: &'a ComputedInnerMap<'g>,
        host_inner: &'a ComputedInnerMap<'g>,
    },
    MultiHostSingleTarget {
        target_inner: &'a ComputedInnerMap<'g>,
        host_inner: &'a ComputedInnerMap<'g>,
    },
    MultiBoth {
        target_inner: &'a ComputedInnerMap<'g>,
        host_inner: &'a ComputedInnerMap<'g>,
    },
}

impl<'g, 'a> ValueDescribe<'g, 'a> {
    #[allow(dead_code)]
    fn description(self) -> &'static str {
        match self {
            ValueDescribe::None => "None",
            ValueDescribe::SingleTarget(_) => "SingleTarget",
            ValueDescribe::SingleHost(_) => "SingleHost",
            ValueDescribe::MultiTarget(_) => "MultiTarget",
            ValueDescribe::MultiHost(_) => "MultiHost",
            ValueDescribe::SingleMatchingBoth { .. } => "SingleMatchingBoth",
            ValueDescribe::SingleNonMatchingBoth { .. } => "SingleNonMatchingBoth",
            ValueDescribe::MultiTargetSingleHost { .. } => "MultiTargetSingleHost",
            ValueDescribe::MultiHostSingleTarget { .. } => "MultiHostSingleTarget",
            ValueDescribe::MultiBoth { .. } => "MultiBoth",
        }
    }

    fn insert(
        self,
        output_single_feature: bool,
        unify_target_host: UnifyTargetHostImpl,
        mut insert_cb: impl FnMut(BuildPlatform, &'a ComputedInnerMap<'g>),
    ) {
        use BuildPlatform::*;

        match self {
            ValueDescribe::None => {
                // Empty, ignore. (This should probably never happen anyway.)
            }
            ValueDescribe::SingleTarget(target_inner) => {
                // Just one way to unify these.
                if output_single_feature {
                    insert_cb(Target, target_inner);
                    if unify_target_host == UnifyTargetHostImpl::ReplicateTargetOnHost {
                        insert_cb(Host, target_inner);
                    }
                }
            }
            ValueDescribe::SingleHost(host_inner) => {
                // Just one way to unify other.
                if output_single_feature {
                    insert_cb(Host, host_inner);
                }
            }
            ValueDescribe::MultiTarget(target_inner) => {
                // Unify features for target.
                insert_cb(Target, target_inner);
                if unify_target_host == UnifyTargetHostImpl::ReplicateTargetOnHost {
                    insert_cb(Host, target_inner);
                }
            }
            ValueDescribe::MultiHost(host_inner) => {
                // Unify features for host.
                insert_cb(Host, host_inner);
            }
            ValueDescribe::SingleMatchingBoth {
                target_inner,
                host_inner,
            } => {
                // Just one way to unify across both.
                if output_single_feature {
                    insert_cb(Target, target_inner);
                    insert_cb(Host, host_inner);
                }
            }
            ValueDescribe::SingleNonMatchingBoth {
                target_inner,
                host_inner,
            } => {
                // Unify features for both across both.
                insert_cb(Target, target_inner);
                insert_cb(Host, host_inner);
                if unify_target_host != UnifyTargetHostImpl::None {
                    insert_cb(Target, host_inner);
                    insert_cb(Host, target_inner);
                }
            }
            ValueDescribe::MultiTargetSingleHost {
                target_inner,
                host_inner,
            } => {
                // Unify features for both across both.
                insert_cb(Target, target_inner);
                insert_cb(Host, host_inner);
                if unify_target_host != UnifyTargetHostImpl::None {
                    insert_cb(Target, host_inner);
                    insert_cb(Host, target_inner);
                }
            }
            ValueDescribe::MultiHostSingleTarget {
                target_inner,
                host_inner,
            } => {
                // Unify features for both across both.
                insert_cb(Target, target_inner);
                insert_cb(Host, host_inner);
                if unify_target_host != UnifyTargetHostImpl::None {
                    insert_cb(Target, host_inner);
                    insert_cb(Host, target_inner);
                }
            }
            ValueDescribe::MultiBoth {
                target_inner,
                host_inner,
            } => {
                // Unify features for both across both.
                insert_cb(Target, target_inner);
                insert_cb(Host, host_inner);
                if unify_target_host != UnifyTargetHostImpl::None {
                    insert_cb(Target, host_inner);
                    insert_cb(Host, target_inner);
                }
            }
        }
    }
}

#[derive(Debug)]
struct OutputMapBuild<'g, 'b> {
    builder: &'b HakariBuilder<'g>,
    output_map: OutputMap<'g>,
    // The dependencies that hakari has added to the output, and the input platform
    // whose simulated builds led to each one.
    inserted_by: HashSet<(InputPlatform, BuildPlatform, &'g PackageId)>,
}

impl<'g, 'b> OutputMapBuild<'g, 'b> {
    fn new(builder: &'b HakariBuilder<'g>) -> Self {
        Self {
            builder,
            output_map: OutputMap::new(),
            inserted_by: HashSet::new(),
        }
    }

    /// Returns true if hakari is done with `package_id`, and can skip it in
    /// this iteration of the fixpoint loop.
    ///
    /// For example, say `platforms` lists x86_64 Linux twice: once without any
    /// options, and once with `--cfg tokio_unstable`. Cargo only allows one
    /// `[target.x86_64-unknown-linux-gnu]` section, so hakari performs a union
    /// and puts the results for both platforms there. Suppose that so far, it
    /// has added:
    ///
    /// * `tokio` with `fs` and `net`, because of builds with `tokio_unstable`.
    /// * `api-client` with `json`, because of builds without it.
    ///
    /// Hakari now simulates building that section with `tokio_unstable`. With
    /// that flag, `api-client` turns on `tokio`'s `tracing` feature, so `tokio`
    /// is built with `fs`, `net`, and `tracing`. The section doesn't have
    /// `tracing` yet, so this returns false, and hakari adds it.
    ///
    /// In the next iteration, the section has all three features, so this returns
    /// true.
    fn is_settled(
        &self,
        input: InputPlatform,
        build_platform: BuildPlatform,
        package_id: &'g PackageId,
        features: &BTreeSet<&'g str>,
    ) -> bool {
        if !self
            .inserted_by
            .contains(&(input, build_platform, package_id))
        {
            return false;
        }

        // Other input platforms can add packages to a shared output triple that
        // turn on more features of this dependency. If that only happens on one
        // of the target and the host, the two have to be unified again.
        //
        // The same thing can happen if the output *isn't* shared, but in that
        // case we don't add the extra features. This is a bug that will
        // probably have to wait for a new dep format version.
        if !self.builder.platforms.shares_output(input) {
            return true;
        }
        let output_key = self.output_key(input, build_platform);
        self.get(output_key, package_id)
            .is_some_and(|(_, output_features)| features.is_subset(output_features))
    }

    fn output_key(&self, input: InputPlatform, build_platform: BuildPlatform) -> OutputKey {
        OutputKey {
            platform: self.builder.platforms.output_for_input(input),
            build_platform,
        }
    }

    fn get(
        &self,
        output_key: OutputKey,
        package_id: &'g PackageId,
    ) -> Option<&(PackageMetadata<'g>, BTreeSet<&'g str>)> {
        match self.output_map.get(&output_key) {
            Some(inner_map) => inner_map.get(package_id),
            None => None,
        }
    }

    fn insert_all<'a>(
        &mut self,
        values: impl IntoIterator<Item = (InputPlatform, &'g PackageId, &'a ComputedValue<'g>)>,
        unify_target_host: UnifyTargetHostImpl,
    ) where
        'g: 'a,
    {
        let independent = match unify_target_host {
            UnifyTargetHostImpl::None => !resolver_unifies_target_and_host(self.builder.resolver),
            UnifyTargetHostImpl::UnifyIfBoth | UnifyTargetHostImpl::ReplicateTargetOnHost => false,
        };
        for (input, dep_id, v) in values {
            if independent {
                // `UnifyTargetHost::None` is set, and the resolver is version 2
                // or 3, which keeps the target's features apart from the
                // host's. So we decide separately whether this dependency needs
                // a line for the target, and whether it needs one for the host.
                for (build_platform, inner) in v.inner_maps() {
                    let min_ways = if self.builder.output_single_feature {
                        1
                    } else {
                        2
                    };
                    if inner.len() >= min_ways {
                        self.insert_inner(input, build_platform, dep_id, inner);
                    }
                }
                continue;
            }

            let describe = v.describe();
            describe.insert(
                self.builder.output_single_feature,
                unify_target_host,
                |build_platform, inner| {
                    self.insert_inner(input, build_platform, dep_id, inner);
                },
            );
        }
    }

    fn insert_inner(
        &mut self,
        input: InputPlatform,
        build_platform: BuildPlatform,
        package_id: &'g PackageId,
        inner: &ComputedInnerMap<'g>,
    ) {
        self.inserted_by.insert((input, build_platform, package_id));
        let output_key = self.output_key(input, build_platform);
        self.insert(
            output_key,
            package_id,
            inner.keys().flat_map(|f| f.iter().copied()),
        )
    }

    fn insert(
        &mut self,
        output_key: OutputKey,
        package_id: &'g PackageId,
        features: impl IntoIterator<Item = &'g str>,
    ) {
        let map = self.output_map.entry(output_key).or_default();
        let graph = self.builder.graph();
        let (_, inner) = map.entry(package_id).or_insert_with(|| {
            (
                graph.metadata(package_id).expect("valid package ID"),
                BTreeSet::new(),
            )
        });
        inner.extend(features);
    }

    /// Returns a build for `InputPlatform::Always`, and one for each input
    /// platform.
    ///
    /// Each build has all the lines that Cargo sees together on that platform:
    /// `[dependencies]` and `[build-dependencies]`, from both the top-level
    /// section and the platform's `[target.<triple>]` section.
    ///
    /// With version 1 of the resolver, Cargo also turns on the features listed
    /// in other platforms' sections. For example, if the Windows section lists
    /// `serde` with `rc`, then a Linux build of `serde` has `rc` too. That line
    /// doesn't cause `serde` to be built on Linux, though, so for version 1 we
    /// put the features from every section in `features_only`.
    ///
    /// We return a build even for platforms that don't have a section of their
    /// own yet, because the top-level lines apply there too, and can cause a
    /// dependency to be built with features that hakari hasn't seen on that
    /// platform.
    ///
    /// We leave out the lines for packages in `final_excludes`, since hakari
    /// never writes them out. If we included them, we'd be simulating a
    /// different workspace-hack from the one that hakari writes, so we could
    /// miss a line that's needed, or add one that isn't.
    fn builds_to_simulate(&self) -> impl Iterator<Item = SimulatedBuild<'g>> {
        let features_only = if resolver_ignores_platforms(self.builder.resolver) {
            self.listed_features(self.output_map.keys().copied())
        } else {
            self.builder.graph.feature_graph().resolve_none()
        };
        let inputs = std::iter::once(InputPlatform::Always)
            .chain(self.builder.platforms.inputs().map(InputPlatform::Platform));
        inputs.map(move |input| {
            // For `InputPlatform::Always`, both of these are
            // `OutputPlatform::Always`. We use a set for deduplication.
            let sections = BTreeSet::from([
                OutputPlatform::Always,
                self.builder.platforms.output_for_input(input),
            ]);
            let features = BuildPlatform::VALUES
                .iter()
                .map(|&build_platform| {
                    let output_keys = sections.iter().map(|&platform| OutputKey {
                        platform,
                        build_platform,
                    });
                    (build_platform, self.listed_features(output_keys))
                })
                .collect();
            SimulatedBuild {
                input,
                features,
                features_only: features_only.clone(),
            }
        })
    }

    /// Returns the features listed so far in the `output_keys` sections,
    /// leaving out the packages in `final_excludes`.
    fn listed_features(&self, output_keys: impl IntoIterator<Item = OutputKey>) -> FeatureSet<'g> {
        let feature_ids = output_keys
            .into_iter()
            .filter_map(|output_key| self.output_map.get(&output_key))
            .flatten()
            .filter(|(package_id, _)| !self.builder.final_excludes.contains(*package_id))
            .flat_map(|(&package_id, (_, features))| {
                features
                    .iter()
                    .map(move |&feature| FeatureId::new(package_id, FeatureLabel::Named(feature)))
            });
        self.builder
            .graph
            .feature_graph()
            .resolve_ids(feature_ids)
            .expect("specified feature IDs are valid")
    }

    fn finish(mut self) -> OutputMap<'g> {
        // Remove all features that are already unified in the "always" set.
        for &build_platform in BuildPlatform::VALUES {
            let always_key = OutputKey {
                platform: OutputPlatform::Always,
                build_platform,
            };

            // Temporarily remove the set to avoid &mut issues.
            let mut always_map = match self.output_map.remove(&always_key) {
                Some(always_map) => always_map,
                None => {
                    // No features unified for the always set.
                    continue;
                }
            };

            if self.builder.dep_format_version >= DepFormatVersion::V3 {
                let section_platforms = SectionPlatforms::new(always_key, self.builder);
                Self::filter_root_features(
                    &mut always_map,
                    &section_platforms,
                    self.builder.output_single_feature,
                );
            }

            for (key, inner_map) in &mut self.output_map {
                // Treat the host and target maps as separate.
                if key.build_platform != build_platform {
                    continue;
                }
                if self.builder.dep_format_version >= DepFormatVersion::V3 {
                    let section_platforms = SectionPlatforms::new(*key, self.builder);
                    Self::filter_root_features(
                        inner_map,
                        &section_platforms,
                        self.builder.output_single_feature,
                    );
                }

                for (package_id, (_always_package, always_features)) in &always_map {
                    let (package, remaining_features) = {
                        let (package, features) = match inner_map.get(package_id) {
                            Some(v) => v,
                            None => {
                                // The package ID isn't present in the platform-specific map --
                                // nothing to be done.
                                continue;
                            }
                        };
                        (*package, features - always_features)
                    };
                    if remaining_features.is_empty() {
                        // No features left.
                        inner_map.remove(package_id);
                    } else {
                        inner_map.insert(package_id, (package, remaining_features));
                    }
                }
            }

            // Put always_map back into the output map.
            self.output_map.insert(always_key, always_map);
        }

        // Remove final-excludes, and get rid of any maps that are empty.
        self.output_map.retain(|_, inner_map| {
            for package_id in &self.builder.final_excludes {
                inner_map.remove(package_id);
            }
            !inner_map.is_empty()
        });

        self.output_map
    }

    /// Removes all features from the map that aren't at the root of the provided feature graph.
    ///
    /// Many crates have a notion of public and private features. Private features are not
    /// intended to be used by consumers of the crate, and are only used by the crate itself.
    ///
    /// As a heuristic, we assume that all root features are public.
    ///
    /// Internal feature dependencies can be platform-specific, so a feature is only removed if the
    /// remaining features turn it on for every platform in `section_platforms`.
    fn filter_root_features(
        inner_map: &mut BTreeMap<&'g PackageId, (PackageMetadata<'g>, BTreeSet<&'g str>)>,
        section_platforms: &SectionPlatforms,
        output_single_feature: bool,
    ) {
        inner_map.retain(|_, (package, features)| {
            // `root_features` doesn't look at platforms. A feature that isn't a
            // root feature might only be turned on for some platforms, so only
            // remove it if the other features turn it on for all of them.
            let root_features = Self::root_features(package, features);
            let mut kept = features.clone();
            for &feature in features.difference(&root_features) {
                kept.remove(feature);
                if !section_platforms.turned_on_everywhere(package, &kept, feature) {
                    kept.insert(feature);
                }
            }

            if kept.is_empty() {
                // No features -- remove it from the map if output_single_feature is false. If
                // it's true, then we might be tracking a feature set that was originally provided
                // as empty to us.
                output_single_feature && features.is_empty()
            } else {
                *features = kept;
                true
            }
        });
    }

    fn root_features(
        package: &PackageMetadata<'g>,
        features: &BTreeSet<&'g str>,
    ) -> BTreeSet<&'g str> {
        let feature_set = package.to_feature_set(named_feature_filter(
            StandardFeatures::None,
            features.iter().copied(),
        ));

        feature_set
            .root_ids(DependencyDirection::Forward)
            .filter_map(|f| match f.label() {
                FeatureLabel::Named(name) => Some(name),
                FeatureLabel::Base => None,
                FeatureLabel::OptionalDependency(name) => {
                    debug_assert!(
                        false,
                        "root features must be named or base, found optional dependency {name}",
                    );
                    None
                }
            })
            .collect()
    }
}

/// A build of the workspace-hack for hakari to simulate on one input platform,
/// made from the lines added so far that apply there.
///
/// Those lines can cause dependencies to be built with features that hakari
/// hasn't seen yet, and the simulation is how hakari finds them.
#[derive(Clone, Debug)]
struct SimulatedBuild<'g> {
    input: InputPlatform,
    /// The features listed by this build's lines.
    ///
    /// The key is `Target` for `[dependencies]` lines, and `Host` for
    /// `[build-dependencies]` lines.
    features: BTreeMap<BuildPlatform, FeatureSet<'g>>,
    /// Features that are turned on in this build, but don't cause their
    /// packages to be built.
    ///
    /// With version 1 of the resolver, these are all the features listed in any
    /// section. With other versions, this is empty.
    features_only: FeatureSet<'g>,
}

/// The platforms that a section of the output applies to.
#[derive(Clone, Debug)]
struct SectionPlatforms<'b> {
    /// `Target` if this is a `[dependencies]` section, and `Host` if it's a
    /// `[build-dependencies]` section.
    build_platform: BuildPlatform,
    /// The target and host platforms of each build that this section applies
    /// to.
    ///
    /// With version 1 of the resolver, there's one entry that matches every
    /// platform.
    ///
    /// This is a list rather than one `PlatformSpec::Platforms`, because that
    /// variant checks whether a dependency is enabled on any of its platforms.
    /// A feature can only be removed if it's turned on for every platform.
    cargo_options: Vec<CargoOptions<'b>>,
}

impl<'b> SectionPlatforms<'b> {
    fn new(output_key: OutputKey, builder: &'b HakariBuilder<'_>) -> Self {
        let OutputKey {
            platform,
            build_platform,
        } = output_key;
        let cargo_options = if resolver_ignores_platforms(builder.resolver) {
            // Version 1 of the resolver turns on features through
            // platform-specific dependencies, even on platforms where those
            // dependencies aren't built.
            let mut cargo_options = CargoOptions::new();
            cargo_options
                .set_resolver(builder.resolver)
                .set_platform(PlatformSpec::Any);
            vec![cargo_options]
        } else {
            builder
                .platforms
                .inputs_for_output(platform)
                .into_iter()
                .map(|input| builder.make_cargo_options(input))
                .collect()
        };
        Self {
            build_platform,
            cargo_options,
        }
    }

    /// Returns true if asking for only the features in `listed` turns on
    /// `feature` for every one of these platforms.
    fn turned_on_everywhere<'g>(
        &self,
        package: &PackageMetadata<'g>,
        listed: &BTreeSet<&'g str>,
        feature: &'g str,
    ) -> bool {
        let feature_id = FeatureId::named(package.id(), feature);
        self.cargo_options.iter().all(|cargo_options| {
            self.turned_on(package, listed, cargo_options)
                .contains(feature_id)
                .expect("feature is known to the graph")
        })
    }

    fn turned_on<'g>(
        &self,
        package: &PackageMetadata<'g>,
        listed: &BTreeSet<&'g str>,
        cargo_options: &CargoOptions<'_>,
    ) -> FeatureSet<'g> {
        let normal_dep_platform =
            cargo_options.platform_for(self.build_platform, DependencyKind::Normal);
        let build_dep_platform =
            cargo_options.platform_for(self.build_platform, DependencyKind::Build);
        let listed_ids = listed
            .iter()
            .map(|feature| FeatureId::named(package.id(), feature));
        package
            .graph()
            .feature_graph()
            .query_forward(listed_ids)
            .expect("listed features are known to the graph")
            .resolve_with_fn(|_, link| {
                // If target features are unknown, the result can be `Unknown`.
                // The feature might be off in that case, so only `Enabled`
                // counts as turning it on.
                link.to().package_id() == package.id()
                    && [
                        link.normal().enabled_on(normal_dep_platform),
                        link.build().enabled_on(build_dep_platform),
                    ]
                    .contains(&EnabledTernary::Enabled)
            })
    }
}

/// Returns true if, with this version of the resolver, Cargo turns on features
/// through platform-specific dependencies even on platforms where it doesn't
/// build those dependencies.
fn resolver_ignores_platforms(resolver: CargoResolverVersion) -> bool {
    match resolver {
        CargoResolverVersion::V1 | CargoResolverVersion::V1Install => true,
        CargoResolverVersion::V2 | CargoResolverVersion::V3 => false,
        // `CargoResolverVersion` is non-exhaustive. We expect any new version
        // to look at platforms, like versions 2 and 3 do.
        _ => false,
    }
}

/// Returns true if, with this version of the resolver, Cargo turns on the same
/// features of a package for the target and the host within each build.
///
/// A package can still have different features for the two across builds. For
/// example, `cargo build -p a` might only build `syn` for the target, and
/// `cargo build -p b` might only build it for the host, with more features.
fn resolver_unifies_target_and_host(resolver: CargoResolverVersion) -> bool {
    match resolver {
        CargoResolverVersion::V1 | CargoResolverVersion::V1Install => true,
        CargoResolverVersion::V2 | CargoResolverVersion::V3 => false,
        // `CargoResolverVersion` is non-exhaustive. We expect any new version
        // to keep the two apart, like versions 2 and 3 do.
        _ => false,
    }
}

#[derive(Copy, Clone, Debug, Eq, PartialEq, Hash)]
enum UnifyTargetHostImpl {
    None,
    UnifyIfBoth,
    ReplicateTargetOnHost,
}

impl UnifyTargetHost {
    fn to_impl(self, graph: &PackageGraph) -> UnifyTargetHostImpl {
        match self {
            UnifyTargetHost::None => UnifyTargetHostImpl::None,
            UnifyTargetHost::UnifyIfBoth => UnifyTargetHostImpl::UnifyIfBoth,
            UnifyTargetHost::ReplicateTargetOnHost => UnifyTargetHostImpl::ReplicateTargetOnHost,
            UnifyTargetHost::Auto => {
                let workspace_set = graph.resolve_workspace();
                // Is any package a proc macro?
                if workspace_set
                    .packages(DependencyDirection::Forward)
                    .any(|package| package.is_proc_macro())
                {
                    return UnifyTargetHostImpl::ReplicateTargetOnHost;
                }

                // Is any package a build dependency of any other?
                if workspace_set
                    .links(DependencyDirection::Forward)
                    .any(|link| link.build().is_present())
                {
                    return UnifyTargetHostImpl::ReplicateTargetOnHost;
                }

                UnifyTargetHostImpl::UnifyIfBoth
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::UnifyTargetHost;
    use camino::Utf8Path;
    use camino_tempfile::Utf8TempDir;
    use fixtures::json::*;
    use guppy::{
        MetadataCommand,
        errors::CfgErrorKind,
        platform::{Cfg, TargetFeatures},
    };
    use std::fs;

    #[test]
    fn unify_target_host_auto() {
        // Test that this "guppy" fixture (which does not have internal proc macros or build deps)
        // turns into "unify if both".
        let res = UnifyTargetHost::Auto.to_impl(JsonFixture::metadata_guppy_78cb7e8().graph());
        assert_eq!(
            res,
            UnifyTargetHostImpl::UnifyIfBoth,
            "no proc macros => unify if both"
        );

        // Test that this "libra" fixture (which has internal proc macros) turns into "replicate
        // target on host".
        let res = UnifyTargetHost::Auto.to_impl(JsonFixture::metadata_libra_9ffd93b().graph());
        assert_eq!(
            res,
            UnifyTargetHostImpl::ReplicateTargetOnHost,
            "proc macros => replicate target on host"
        );

        // Test that the "builddep" fixture (which has an internal build dependency) turns into
        // "replicate target on host".
        let res = UnifyTargetHost::Auto.to_impl(JsonFixture::metadata_builddep().graph());
        assert_eq!(
            res,
            UnifyTargetHostImpl::ReplicateTargetOnHost,
            "internal build deps => replicate target on host"
        );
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
        let output_ids: BTreeSet<&PackageId> =
            hakari.output_map[&target_key].keys().copied().collect();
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

        for &(input, package_id) in hakari.computed_map.keys() {
            let package = graph.metadata(package_id).expect("package is in the graph");
            assert!(
                !package.in_workspace(),
                "the computed map only has third-party packages, but {} \
                 is a workspace member (input platform: {input:?})",
                package.name()
            );
        }

        for (output_key, inner_map) in &hakari.output_map {
            for (package, _) in inner_map.values() {
                assert!(
                    !package.in_workspace(),
                    "the output map only has third-party packages, but {} \
                     is a workspace member (output key: {output_key:?})",
                    package.name()
                );
            }
        }
    }

    #[test]
    fn hakari_reverse_deps_not_unified() {
        let builder = reverse_dep_builder();
        let graph = builder.graph();
        let leaf_id = PackageId::new(METADATA_HAKARI_REVERSE_DEP_LEAF);
        let hakari = builder.compute();

        let expected_excludes = expected_structural_excludes();
        let structural_excludes: BTreeSet<PackageId> =
            hakari.structural_excludes().cloned().collect();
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
            .keys()
            .map(|(_, package_id)| *package_id)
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
        let output_keys: BTreeSet<OutputKey> = hakari.output_map.keys().copied().collect();
        assert_eq!(
            output_keys,
            [target_key, host_key].into_iter().collect(),
            "hrd-member-build's build-dependency on the hakari package makes \
             UnifyTargetHost::Auto resolve to replicate-target-on-host, so leaf's target \
             entry is replicated under the always/host key alongside always/target"
        );
        for key in [target_key, host_key] {
            let map = &hakari.output_map[&key];
            let output_ids: BTreeSet<&PackageId> = map.keys().copied().collect();
            let expected_ids: BTreeSet<&PackageId> = [&leaf_id].into_iter().collect();
            assert_eq!(
                output_ids, expected_ids,
                "[{key:?}] only leaf is unified: its features differ across workspace \
                 members, and every other third-party package would form a cycle"
            );
            assert_eq!(
                map[&leaf_id].1,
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
        let via_member_published_id =
            PackageId::new(METADATA_HAKARI_REVERSE_DEP_VIA_MEMBER_PUBLISHED);
        let via_member_dev_id = PackageId::new(METADATA_HAKARI_REVERSE_DEP_VIA_MEMBER_DEV);
        let via_member_unlinked_id =
            PackageId::new(METADATA_HAKARI_REVERSE_DEP_VIA_MEMBER_UNLINKED);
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
        let target_map = &hakari.output_map[&target_key];
        let output_ids: BTreeSet<&PackageId> = target_map.keys().copied().collect();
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

    fn reverse_dep_builder() -> HakariBuilder<'static> {
        let fixture = JsonFixture::metadata_hakari_reverse_dep();
        let hakari_id = fixture
            .details()
            .hakari_package()
            .expect("hakari-reverse-dep fixture names a hakari package");
        HakariBuilder::new(fixture.graph(), Some(hakari_id)).expect("hakari builder is created")
    }

    // --- Input platforms that share a triple ---

    const SHARED_TRIPLE: &str = "x86_64-unknown-linux-gnu";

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

    // --- Platform-specific features ---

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
            platform_specific_feature_workspace(y_target, Some("cfg(unix)"))
                .assert_output_verifies(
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
    fn platform_specific_feature_workspace(
        y_target: &str,
        x_target: Option<&str>,
    ) -> TempWorkspace {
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

    // --- Platforms with flags and target features ---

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
        let original = Platform::new("aarch64-apple-darwin", TargetFeatures::Unknown)
            .expect("triple is known");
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

        let invalid_feature = Platform::new(SHARED_TRIPLE, TargetFeatures::features(["+sse2"]))
            .expect("triple is known");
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

    // --- Top-level lines on configured platforms ---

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
    fn final_excludes_not_simulated_with_resolver_1() {
        // Hakari has to add `x` with `p`, although the only package that asks
        // for `p` is `excluded`, a final exclude that hakari never writes out.
        //
        // * `one` builds `leaf` and `excluded` with `y`, and `two` builds them
        //   without `y`. So hakari adds both of them with `y`, and then removes
        //   `excluded` from the output.
        // * `one` and `two` build `x` with `p`, because `excluded` asks for it.
        //
        // `leaf` doesn't ask for `p`, so the workspace-hack's `leaf` line by
        // itself builds `x` without `p`. Hakari finds this out by simulating a
        // build of the lines, and it has to leave `excluded` out of that build.
        // Otherwise, the build would have `x` with `p`, and hakari would never
        // add `x`.
        //
        // With version 1 of the resolver, the simulated build also has a
        // `features_only` list, whose features are turned on without building
        // their packages. `excluded` has to be left out of that list too.
        let workspace = TempWorkspace::new(
            &[
                (
                    "excluded",
                    r#"
                    [features]
                    y = []

                    [dependencies]
                    x = { path = "../x", features = ["p"] }
                    "#,
                ),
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
                    leaf = { path = "../../third-party/leaf", features = ["y"] }
                    "#,
                ),
                (
                    "two",
                    r#"
                    [dependencies]
                    excluded = { path = "../../third-party/excluded" }
                    leaf = { path = "../../third-party/leaf" }
                    "#,
                ),
            ],
        );
        let graph = workspace.graph();
        let excluded = graph
            .packages()
            .find(|package| package.name() == "excluded")
            .expect("excluded is in the graph");
        let mut builder = shared_triple_builder(&graph, &[None]);
        builder
            .set_resolver(CargoResolverVersion::V1)
            .add_final_excludes([excluded.id()])
            .expect("excluded is known to the graph");
        assert_eq!(
            OutputSection::all(&builder.compute()),
            [OutputSection {
                triple: None,
                build_platform: BuildPlatform::Target,
                packages: BTreeMap::from([
                    ("leaf", BTreeSet::from(["y"])),
                    ("x", BTreeSet::from(["p"])),
                ]),
            }],
        );
    }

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
                let packages = ["x", "y", "z"]
                    .map(|name| section.packages.get(name).cloned().unwrap_or_default());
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

    #[test]
    fn final_excludes_not_simulated_on_platform() {
        // This is like `top_level_lines_simulated_on_platform_without_section`,
        // except `leaf` is a final exclude, so hakari never writes it out. That
        // means that on Linux, `x` is always built with `p`, and there's nothing
        // to unify.
        let workspace = top_level_leaf_workspace("cfg(unix)", "", "");
        let graph = workspace.graph();
        let leaf = graph
            .packages()
            .find(|package| package.name() == "leaf")
            .expect("leaf is in the graph");
        let mut builder = shared_triple_builder(&graph, &[None]);
        builder
            .add_final_excludes([leaf.id()])
            .expect("leaf is known to the graph");

        let hakari = builder.clone().compute();
        assert_eq!(OutputSection::all(&hakari), [], "there's nothing to unify");
        // The workspace-hack is already empty, so there's no need to write it.
        assert!(
            builder.verify().is_ok(),
            "an empty workspace-hack passes verification"
        );
    }

    #[test]
    fn dependencies_of_final_excludes_not_added() {
        // The output should be empty, even though `leaf` depends on `x` without
        // `p`.
        //
        // * `x` is always built with `p`, because `one` and `two` ask for it.
        // * `one` builds `leaf` with `y`, and `two` builds it without `y`. But
        //   `leaf` is a final exclude, so hakari never writes it out.
        //
        // The workspace-hack has no `leaf` line, so nothing in it builds `x`
        // without `p`.
        let workspace = TempWorkspace::new(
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
                    leaf = { path = "../../third-party/leaf", features = ["y"] }
                    x = { path = "../../third-party/x", features = ["p"] }
                    "#,
                ),
                (
                    "two",
                    r#"
                    [dependencies]
                    leaf = { path = "../../third-party/leaf" }
                    x = { path = "../../third-party/x", features = ["p"] }
                    "#,
                ),
            ],
        );
        let graph = workspace.graph();
        let leaf = graph
            .packages()
            .find(|package| package.name() == "leaf")
            .expect("leaf is in the graph");
        let mut builder = shared_triple_builder(&graph, &[None]);
        builder
            .add_final_excludes([leaf.id()])
            .expect("leaf is known to the graph");
        assert_eq!(OutputSection::all(&builder.compute()), []);
    }

    /// Creates a workspace where `one` builds `leaf` with `y`, and `two` builds
    /// it without `y`.
    ///
    /// On platforms that match `target`, both of them build `leaf` with `y`, and
    /// `x` with `p`. `leaf` always turns on `x` without `p`.
    ///
    /// `one_extra` and `two_extra` are more dependencies for `one` and `two` on
    /// platforms that match `target`.
    fn top_level_leaf_workspace(target: &str, one_extra: &str, two_extra: &str) -> TempWorkspace {
        let [one, two] =
            [(r#"["y"]"#, one_extra), ("[]", two_extra)].map(|(leaf_features, extra)| {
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

    /// The ways a package is built on one input platform.
    #[derive(Debug, Eq, PartialEq)]
    struct ComputedBuild<'a> {
        flags: Vec<&'a str>,
        package: &'a str,
        target_features: Vec<BTreeSet<&'a str>>,
        host_features: Vec<BTreeSet<&'a str>>,
    }

    impl<'a> ComputedBuild<'a> {
        /// Returns everything in the computed map. All the packages in it must
        /// be platform-specific.
        fn all(hakari: &'a Hakari<'_>) -> Vec<Self> {
            hakari
                .computed_map
                .iter()
                .map(|(&(input, package_id), value)| {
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
                    Self {
                        flags: platform.cfgs().map(cfg_name).collect(),
                        package: package.name(),
                        target_features: value.target_inner.keys().cloned().collect(),
                        host_features: value.host_inner.keys().cloned().collect(),
                    }
                })
                .collect()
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
    struct OutputSection<'a> {
        /// `None` if not a `[target.<triple>]` section.
        triple: Option<&'a str>,
        build_platform: BuildPlatform,
        /// Package names, and the features listed for each.
        packages: BTreeMap<&'a str, BTreeSet<&'a str>>,
    }

    impl<'a> OutputSection<'a> {
        fn all(hakari: &'a Hakari<'_>) -> Vec<Self> {
            hakari
                .output_map
                .iter()
                .map(|(key, packages)| {
                    let triple = match key.platform {
                        OutputPlatform::Always => None,
                        OutputPlatform::Platform(idx) => {
                            Some(hakari.output_triple(idx).expect("index is valid"))
                        }
                    };
                    let packages = packages
                        .values()
                        .map(|(package, features)| (package.name(), features.clone()))
                        .collect();
                    Self {
                        triple,
                        build_platform: key.build_platform,
                        packages,
                    }
                })
                .collect()
        }
    }

    pub(super) struct TempWorkspace {
        dir: Utf8TempDir,
    }

    impl TempWorkspace {
        pub(super) fn new(third_party: &[(&str, &str)], members: &[(&str, &str)]) -> Self {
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

        pub(super) fn graph(&self) -> PackageGraph {
            MetadataCommand::new()
                .manifest_path(self.dir.path().join("workspace/Cargo.toml"))
                .build_graph()
                .expect("package graph built")
        }

        /// Runs hakari with one platform for each element of `flags`, all with
        /// the same triple, and checks that the output matches `expected` and
        /// passes verification.
        fn assert_output_verifies(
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

    fn shared_triple_platform(target_features: TargetFeatures, flag: Option<&str>) -> Platform {
        let mut platform = Platform::new(SHARED_TRIPLE, target_features).expect("triple is known");
        platform.add_cfgs(flag.map(|flag| flag.parse().expect("flag is a valid cfg")));
        platform
    }

    pub(super) fn shared_triple_builder<'g>(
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
}

#[cfg(all(test, feature = "proptest1"))]
mod proptests {
    use super::{
        tests::{TempWorkspace, shared_triple_builder},
        *,
    };
    use proptest::{
        collection::{btree_map, btree_set, vec},
        option,
        prelude::*,
        sample::{select, subsequence},
    };

    const RANDOM_FEATURES: [&str; 4] = ["a", "b", "dep-one", "dep-two"];

    /// Returns a random manifest for a package with the features in
    /// `RANDOM_FEATURES`. `dep-one` and `dep-two` are also optional dependencies.
    fn random_features_manifest() -> impl Strategy<Value = String> {
        let feature_values = btree_set(
            select(vec![
                "a",
                "b",
                "dep-one",
                "dep-one/r",
                "dep-two/r",
                "dep-two?/r",
            ]),
            0..3,
        );
        let dep_target = option::of(select(vec![
            "cfg(unix)",
            "cfg(windows)",
            "cfg(my_flag)",
            "cfg(not(my_flag))",
        ]));
        let dep_section = select(vec!["dependencies", "build-dependencies"]);
        (
            vec(feature_values, RANDOM_FEATURES.len()),
            vec((dep_target, dep_section), 2),
        )
            .prop_map(|(feature_values, deps)| {
                let mut manifest = "[features]\n".to_owned();
                for (feature, mut values) in RANDOM_FEATURES.into_iter().zip(feature_values) {
                    // Cargo doesn't allow features to turn on themselves.
                    values.remove(feature);
                    let mut values: Vec<_> = values.into_iter().map(str::to_owned).collect();
                    if feature.starts_with("dep-") {
                        values.push(format!("dep:{feature}"));
                    }
                    manifest.push_str(&format!("{feature} = {values:?}\n"));
                }
                for (name, (target, section)) in ["dep-one", "dep-two"].into_iter().zip(deps) {
                    let table = match target {
                        Some(target) => format!("target.'{target}'.{section}"),
                        None => section.to_owned(),
                    };
                    manifest.push_str(&format!(
                        "[{table}.{name}]\n\
                         path = \"../../third-party/{name}\"\n\
                         optional = true\n",
                    ));
                }
                manifest
            })
    }

    /// Tests that filtering a line doesn't change which features are turned on,
    /// and that every feature it keeps other than the root features is needed.
    #[test]
    fn filtered_features_turn_on_the_same_features() {
        let line = (
            btree_set(select(RANDOM_FEATURES.to_vec()), 1..=RANDOM_FEATURES.len()),
            vec(select(vec![None, Some("my_flag")]), 1..4),
            any::<CargoResolverVersion>(),
        );
        // Each case runs `cargo metadata`, which is slow. So limit the number of
        // cases, and test several lines in each one.
        let strategy = (random_features_manifest(), vec(line, 1..16));
        proptest!(ProptestConfig::with_cases(64), |((manifest, lines) in strategy)| {
            let dep_manifest = "[features]\nr = []\n";
            let workspace = TempWorkspace::new(
                &[("dep-one", dep_manifest), ("dep-two", dep_manifest)],
                &[("x", &manifest)],
            );
            let graph = workspace.graph();
            let package = graph.workspace().member_by_name("x").expect("x is a member");
            for (asked_for, flags, resolver) in lines {
                let mut builder = shared_triple_builder(&graph, &flags);
                builder.set_resolver(resolver);
                let platforms = &builder.platforms;

                // Asks guppy's Cargo simulation which of the package's features are on.
                let turned_on = |features: &BTreeSet<&str>, platform_spec: &PlatformSpec| {
                    let feature_ids = features
                        .iter()
                        .map(|feature| FeatureId::named(package.id(), feature));
                    let mut options = CargoOptions::new();
                    options.set_resolver(resolver).set_platform(platform_spec.clone());
                    let cargo_set = graph
                        .feature_graph()
                        .resolve_ids(feature_ids)
                        .expect("features are known to the graph")
                        .into_cargo_set(&options)
                        .expect("Cargo build simulated");
                    let feature_list = cargo_set
                        .target_features()
                        .features_for(package.id())
                        .expect("package is known to the graph")
                        .expect("package is built");
                    feature_list.named_features().collect::<BTreeSet<_>>()
                };

                let first_input = platforms.inputs().next().expect("there's an input platform");
                let sections = [
                    (OutputPlatform::Always, vec![PlatformSpec::Always]),
                    (
                        platforms.output_for_input(InputPlatform::Platform(first_input)),
                        platforms
                            .inputs()
                            .map(|idx| platforms.platform_spec(InputPlatform::Platform(idx)))
                            .collect(),
                    ),
                ];
                for (platform, platform_specs) in sections {
                    let output_key = OutputKey {
                        platform,
                        build_platform: BuildPlatform::Target,
                    };
                    let section_platforms = SectionPlatforms::new(output_key, &builder);

                    // Lines come from simulated builds, so before filtering, they have
                    // every feature that they turn on.
                    let mut features = asked_for.clone();
                    loop {
                        let added: BTreeSet<_> = platform_specs
                            .iter()
                            .flat_map(|spec| turned_on(&features, spec))
                            .collect();
                        if added.is_subset(&features) {
                            break;
                        }
                        features.extend(added);
                    }

                    let mut inner_map = BTreeMap::from([(package.id(), (package, features.clone()))]);
                    OutputMapBuild::filter_root_features(&mut inner_map, &section_platforms, false);
                    let (_, filtered) = &inner_map[package.id()];

                    let same_features = |candidate: &BTreeSet<&str>| {
                        platform_specs
                            .iter()
                            .all(|spec| turned_on(candidate, spec) == turned_on(&features, spec))
                    };
                    assert!(
                        filtered.is_subset(&features),
                        "{filtered:?} only has features from {features:?}"
                    );
                    assert!(
                        same_features(filtered),
                        "{filtered:?} turns on the same features as {features:?} \
                         for {platform:?}, with manifest:\n{manifest}"
                    );

                    let root_features = OutputMapBuild::root_features(&package, &features);
                    assert!(
                        root_features.is_subset(filtered),
                        "{filtered:?} has all of the root features {root_features:?} \
                         for {platform:?}, with manifest:\n{manifest}"
                    );
                    for &feature in filtered.difference(&root_features) {
                        let mut others = filtered.clone();
                        others.remove(feature);
                        assert!(
                            !same_features(&others),
                            "{feature} is needed in {filtered:?} \
                             for {platform:?}, with manifest:\n{manifest}"
                        );
                    }
                }
            }
        });
    }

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
        const MEMBER_TARGET: &[Option<&str>] =
            &[None, Some("cfg(my_flag)"), Some("cfg(not(my_flag))")];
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
}
