// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Manage configuration and generate summaries for `hakari`.
//!
//! Requires the `cli-support` feature to be enabled.

use crate::{
    HakariBuilder, HakariOutputOptions, PlatformError, TomlOutError, UnifyTargetHost,
    hakari::{DepFormatVersion, WorkspaceHackLineStyle},
};
use guppy::{
    graph::{PackageGraph, cargo::CargoResolverVersion, summaries::PackageSetSummary},
    platform::PlatformSummary,
};
use serde::{
    Deserialize, Deserializer, Serialize,
    de::{MapAccess, Visitor, value::MapAccessDeserializer},
};
use std::{collections::BTreeMap, fmt, str::FromStr};
use thiserror::Error;

/// The location of the configuration used by `cargo hakari`, relative to the workspace root.
pub static DEFAULT_CONFIG_PATH: &str = ".config/hakari.toml";

/// The fallback location, used by previous versions of `cargo hakari`.
pub static FALLBACK_CONFIG_PATH: &str = ".guppy/hakari.toml";

/// Configuration for `hakari`.
///
/// Requires the `cli-support` feature to be enabled.
#[derive(Clone, Debug, Serialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub struct HakariConfig {
    /// Builder options.
    #[serde(flatten)]
    pub builder: HakariBuilderSummary,

    /// Output options.
    #[serde(flatten)]
    pub output: OutputOptionsSummary,
}

/// Deserialize is implemented separately rather than using `serde(flatten)` for
/// better error messages.
impl<'de> Deserialize<'de> for HakariConfig {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        deserializer.deserialize_map(HakariConfigVisitor)
    }
}

struct HakariConfigVisitor;

impl<'de> Visitor<'de> for HakariConfigVisitor {
    type Value = HakariConfig;

    fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("struct HakariConfig")
    }

    fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
    where
        A: MapAccess<'de>,
    {
        let HakariConfigDe {
            hakari_package,
            resolver,
            unify_target_host,
            output_single_feature,
            dep_format_version,
            workspace_hack_line_style,
            platforms,
            traversal_excludes,
            final_excludes,
            registries,
            exact_versions,
            absolute_paths,
            builder_summary,
        } = HakariConfigDe::deserialize(MapAccessDeserializer::new(map))?;
        Ok(HakariConfig {
            builder: HakariBuilderSummary {
                hakari_package,
                resolver,
                unify_target_host,
                output_single_feature,
                dep_format_version,
                workspace_hack_line_style,
                platforms,
                traversal_excludes,
                final_excludes,
                registries,
            },
            output: OutputOptionsSummary {
                exact_versions,
                absolute_paths,
                builder_summary,
            },
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "kebab-case")]
struct HakariConfigDe {
    hakari_package: Option<String>,
    #[serde(alias = "version")]
    resolver: CargoResolverVersion,
    #[serde(default)]
    unify_target_host: UnifyTargetHost,
    #[serde(default)]
    output_single_feature: bool,
    #[serde(default)]
    dep_format_version: DepFormatVersion,
    #[serde(default)]
    workspace_hack_line_style: WorkspaceHackLineStyle,
    #[serde(default, with = "platforms_impl")]
    platforms: Vec<PlatformSummary>,
    #[serde(default)]
    traversal_excludes: PackageSetSummary,
    #[serde(default)]
    final_excludes: PackageSetSummary,
    #[serde(default, with = "registries_impl")]
    registries: BTreeMap<String, String>,
    #[serde(default)]
    exact_versions: bool,
    #[serde(default)]
    absolute_paths: bool,
    #[serde(default)]
    builder_summary: bool,
}

impl FromStr for HakariConfig {
    type Err = toml::de::Error;

    /// Deserializes a [`HakariConfig`] from the given TOML string.
    fn from_str(input: &str) -> Result<Self, Self::Err> {
        toml::from_str(input)
    }
}

/// A `HakariBuilder` in serializable form. This forms the configuration file format for `hakari`.
///
/// For an example, see the
/// [cargo-hakari README](https://github.com/guppy-rs/guppy/tree/main/tools/hakari#configuration).
///
/// Requires the `cli-support` feature to be enabled.
// NOTE: This must stay in sync with `HakariConfigDe`.
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub struct HakariBuilderSummary {
    /// The name of the Hakari package in the workspace.
    pub hakari_package: Option<String>,

    /// The Cargo resolver version used.
    ///
    /// For more information, see the documentation for [`CargoResolverVersion`].
    #[serde(alias = "version")]
    pub resolver: CargoResolverVersion,

    /// Unification across target and host.
    #[serde(default)]
    pub unify_target_host: UnifyTargetHost,

    /// Whether all dependencies were unified.
    #[serde(default)]
    pub output_single_feature: bool,

    /// Format version for hakari.
    #[serde(default)]
    pub dep_format_version: DepFormatVersion,

    /// Format kind for `workspace-hack = { ... }` lines.
    #[serde(default)]
    pub workspace_hack_line_style: WorkspaceHackLineStyle,

    /// The platforms used by the `HakariBuilder`.
    ///
    /// In a config file, each platform is either a triple string or a table.
    /// For more, see [the `cargo hakari`
    /// documentation](https://docs.rs/cargo-hakari/latest/cargo_hakari/config).
    #[serde(default, with = "platforms_impl")]
    pub platforms: Vec<PlatformSummary>,

    /// The list of packages excluded during graph traversals.
    #[serde(default)]
    pub traversal_excludes: PackageSetSummary,

    /// The list of packages excluded from the final output.
    #[serde(default)]
    pub final_excludes: PackageSetSummary,

    /// The list of alternate registries, as a map of name to URL.
    ///
    /// This is a temporary workaround until [Cargo issue #9052](https://github.com/rust-lang/cargo/issues/9052)
    /// is resolved.
    #[serde(
        default,
        skip_serializing_if = "BTreeMap::is_empty",
        with = "registries_impl"
    )]
    pub registries: BTreeMap<String, String>,
}

impl HakariBuilderSummary {
    /// Creates a new `HakariBuilderSummary` from a builder.
    ///
    /// Requires the `cli-support` feature to be enabled.
    pub fn new(builder: &HakariBuilder<'_>) -> Self {
        Self {
            hakari_package: builder
                .hakari_package()
                .map(|package| package.name().to_string()),
            platforms: builder
                .platforms()
                .map(|platform| platform.to_summary())
                .collect(),
            resolver: builder.resolver(),
            traversal_excludes: PackageSetSummary::from_package_ids(
                builder.graph(),
                builder.traversal_excludes_only(),
            )
            .expect("all package IDs are valid"),
            final_excludes: PackageSetSummary::from_package_ids(
                builder.graph(),
                builder.final_excludes(),
            )
            .expect("all package IDs are valid"),
            registries: builder
                .registries
                .iter()
                .map(|registry| (registry.name.clone(), registry.url.clone()))
                .collect(),
            unify_target_host: builder.unify_target_host(),
            output_single_feature: builder.output_single_feature(),
            dep_format_version: builder.dep_format_version,
            workspace_hack_line_style: builder.workspace_hack_line_style,
        }
    }

    /// Creates a `HakariBuilder` from this summary and a `PackageGraph`.
    ///
    /// Returns an error if this summary references a package that's not present, or if there was
    /// some other issue while creating a `HakariBuilder` from this summary.
    pub fn to_hakari_builder<'g>(
        &self,
        graph: &'g PackageGraph,
    ) -> Result<HakariBuilder<'g>, FromSummaryError> {
        HakariBuilder::from_summary(graph, self)
    }

    /// Serializes this summary to a TOML string.
    ///
    /// Returns an error if writing out the TOML was unsuccessful.
    pub fn to_string(&self) -> Result<String, toml::ser::Error> {
        let mut dst = String::new();
        self.write_to_string(&mut dst)?;
        Ok(dst)
    }

    /// Serializes this summary to a TOML string, and adds `#` comment markers to the beginning of
    /// each line.
    ///
    /// Returns an error if writing out the TOML was unsuccessful.
    pub fn write_comment(&self, mut out: impl fmt::Write) -> Result<(), TomlOutError> {
        // Begin with a comment.
        let summary = self.to_string().map_err(|err| TomlOutError::Toml {
            context: "while serializing HakariBuilderSummary as comment".into(),
            err,
        })?;
        for line in summary.lines() {
            if line.is_empty() {
                writeln!(out, "#")?;
            } else {
                writeln!(out, "# {line}")?;
            }
        }
        Ok(())
    }

    /// Writes out the contents of this summary as TOML to the given string.
    ///
    /// Returns an error if writing out the TOML was unsuccessful.
    pub fn write_to_string(&self, dst: &mut String) -> Result<(), toml::ser::Error> {
        let table = toml::Table::try_from(self)?;
        guppy::graph::summaries::toml_compat::write_table(&table, dst)
    }
}

impl HakariBuilder<'_> {
    /// Converts this `HakariBuilder` to a serializable summary.
    ///
    /// Requires the `cli-support` feature to be enabled.
    pub fn to_summary(&self) -> HakariBuilderSummary {
        HakariBuilderSummary::new(self)
    }
}

/// An error that occurred while creating a [`HakariBuilder`] from a
/// [`HakariBuilderSummary`].
#[derive(Debug, Error)]
#[non_exhaustive]
pub enum FromSummaryError {
    /// The summary names a package, registry, or target triple that guppy
    /// couldn't find.
    #[error(transparent)]
    Guppy {
        /// The error from guppy.
        #[from]
        error: guppy::Error,
    },

    /// The summary has a custom platform, or a platform with an invalid flag or
    /// target feature.
    ///
    /// Deserializing a summary rejects these too, so you only get this variant
    /// if your own code added such a platform to
    /// [`platforms`](HakariBuilderSummary::platforms).
    #[error(transparent)]
    Platform {
        /// Which platform was rejected, and why.
        #[from]
        error: PlatformError,
    },
}

/// Options for `hakari` TOML output, in serializable form.
///
/// TODO: add a configuration.md file.
// NOTE: This must stay in sync with `HakariConfigDe`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, Eq, PartialEq)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub struct OutputOptionsSummary {
    /// Output exact versions in package version fields.
    #[serde(default)]
    exact_versions: bool,

    /// Output absolute paths for path dependencies.
    #[serde(default)]
    absolute_paths: bool,

    /// Output a [`HakariBuilderSummary`] as comments.
    #[serde(default)]
    builder_summary: bool,
}

impl OutputOptionsSummary {
    /// Creates a new `OutputOptionsSummary`.
    pub fn new(options: &HakariOutputOptions) -> Self {
        Self {
            exact_versions: options.exact_versions,
            absolute_paths: options.absolute_paths,
            builder_summary: options.builder_summary,
        }
    }

    /// Converts this summary to the options.
    pub fn to_options(&self) -> HakariOutputOptions {
        HakariOutputOptions {
            exact_versions: self.exact_versions,
            absolute_paths: self.absolute_paths,
            builder_summary: self.builder_summary,
        }
    }
}

mod platforms_impl {
    use super::*;
    use serde::{Serializer, de};

    /// Writes the platforms as triple strings, or as tables if any of them sets
    /// options such as flags.
    ///
    /// Earlier versions of hakari only wrote strings. We still write strings
    /// when we can, so that upgrading hakari doesn't change the
    /// `builder-summary` comment in a generated `Cargo.toml`. If one platform
    /// needs a table, we write tables for all of them.
    pub fn serialize<S>(platforms: &[PlatformSummary], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        if platforms.iter().all(|platform| platform.is_triple_only()) {
            serializer.collect_seq(platforms.iter().map(|platform| &platform.triple))
        } else {
            platforms.serialize(serializer)
        }
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<Vec<PlatformSummary>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let platforms = Vec::<CheckedPlatform>::deserialize(deserializer)?;
        Ok(platforms
            .into_iter()
            .map(|CheckedPlatform(platform)| platform)
            .collect())
    }

    /// A [`PlatformSummary`] that fails to deserialize if it's a custom
    /// platform, or has an invalid flag or target feature.
    ///
    /// We check this while deserializing each platform, rather than after
    /// reading the whole list, so that toml's error points at the platform with
    /// the problem.
    #[derive(Deserialize)]
    struct CheckedPlatform(#[serde(deserialize_with = "deserialize_checked")] PlatformSummary);

    fn deserialize_checked<'de, D>(deserializer: D) -> Result<PlatformSummary, D::Error>
    where
        D: Deserializer<'de>,
    {
        let platform = PlatformSummary::deserialize(deserializer)?;
        PlatformError::check_summary(&platform).map_err(de::Error::custom)?;
        Ok(platform)
    }
}

mod registries_impl {
    use super::*;
    use serde::{Deserializer, Serializer};

    #[derive(Debug, Deserialize)]
    #[serde(deny_unknown_fields)]
    struct RegistryDe {
        index: String,
    }

    #[derive(Debug, Serialize)]
    struct RegistrySer<'a> {
        index: &'a str,
    }

    /// Serializes a path using forward slashes.
    pub fn serialize<S>(
        registry_map: &BTreeMap<String, String>,
        serializer: S,
    ) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        let ser_map: BTreeMap<_, _> = registry_map
            .iter()
            .map(|(name, index)| {
                (
                    name.as_str(),
                    RegistrySer {
                        index: index.as_str(),
                    },
                )
            })
            .collect();
        ser_map.serialize(serializer)
    }

    /// Deserializes a path, converting forward slashes to backslashes.
    pub fn deserialize<'de, D>(deserializer: D) -> Result<BTreeMap<String, String>, D::Error>
    where
        D: Deserializer<'de>,
    {
        let de_map = BTreeMap::<String, RegistryDe>::deserialize(deserializer)?;
        let registry_map = de_map
            .into_iter()
            .map(|(name, RegistryDe { index })| (name, index))
            .collect();
        Ok(registry_map)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use fixtures::json::*;
    use guppy::errors::CfgErrorKind;

    #[test]
    fn parse_registries() {
        static PARSE_REGISTRIES_INPUT: &str = r#"
        resolver = "2"

        [traversal-excludes]
        third-party = [
            { name = "serde_derive", registry = "my-registry" },
        ]

        [registries]
        my-registry = { index = "https://github.com/fakeorg/crates.io-index" }
        your-registry = { index = "https://foobar" }
        "#;

        let summary: HakariBuilderSummary =
            toml::from_str(PARSE_REGISTRIES_INPUT).expect("failed to parse toml");
        // Need an arbitrary graph for this.
        let builder = summary
            .to_hakari_builder(JsonFixture::metadata_alternate_registries().graph())
            .expect("summary => builder conversion");

        assert_eq!(
            summary.registries.get("my-registry").map(|s| s.as_str()),
            Some(METADATA_ALTERNATE_REGISTRY_URL),
            "my-registry is correct"
        );
        assert_eq!(
            summary.registries.get("your-registry").map(|s| s.as_str()),
            Some("https://foobar"),
            "your-registry is correct"
        );

        let summary2 = builder.to_summary();
        let builder2 = summary
            .to_hakari_builder(JsonFixture::metadata_alternate_registries().graph())
            .expect("summary2 => builder2 conversion");
        assert_eq!(
            builder.traversal_excludes, builder2.traversal_excludes,
            "builder == builder2 traversal excludes"
        );

        let serialized = toml::to_string(&summary2).expect("serialized to TOML correctly");
        let summary3: HakariBuilderSummary =
            toml::from_str(&serialized).expect("deserialized from TOML correctly");
        assert_eq!(
            summary2, summary3,
            "summary => serialized => summary roundtrip"
        );
    }

    #[test]
    fn platforms_serialize_uniformly() {
        let cases = [
            (
                r#"["x86_64-unknown-linux-gnu", { triple = "aarch64-apple-darwin" }]"#,
                concat!(
                    "platforms = ['x86_64-unknown-linux-gnu', 'aarch64-apple-darwin']\n",
                    "\n",
                    "[traversal-excludes]\n",
                ),
            ),
            (
                r#"[{ triple = "aarch64-apple-darwin", debug-assertions = false }]"#,
                concat!(
                    "\n",
                    "[[platforms]]\n",
                    "triple = 'aarch64-apple-darwin'\n",
                    "target-features = 'unknown'\n",
                    "debug-assertions = false\n",
                    "\n",
                    "[traversal-excludes]\n",
                ),
            ),
            (
                r#"[
                    "x86_64-unknown-linux-gnu",
                    { triple = "x86_64-unknown-linux-gnu", flags = ["foo", 'foo="bar"'] },
                    { triple = "aarch64-apple-darwin", target-features = ["neon"] },
                    { triple = "aarch64-apple-darwin", debug-assertions = false },
                ]"#,
                concat!(
                    "\n",
                    "[[platforms]]\n",
                    "triple = 'x86_64-unknown-linux-gnu'\n",
                    "target-features = 'unknown'\n",
                    "\n",
                    "[[platforms]]\n",
                    "triple = 'x86_64-unknown-linux-gnu'\n",
                    "target-features = 'unknown'\n",
                    "flags = ['foo', 'foo=\"bar\"']\n",
                    "\n",
                    "[[platforms]]\n",
                    "triple = 'aarch64-apple-darwin'\n",
                    "target-features = ['neon']\n",
                    "\n",
                    "[[platforms]]\n",
                    "triple = 'aarch64-apple-darwin'\n",
                    "target-features = 'unknown'\n",
                    "debug-assertions = false\n",
                    "\n",
                    "[traversal-excludes]\n",
                ),
            ),
        ];
        let graph = JsonFixture::metadata1().graph();
        for (platforms, expected) in cases {
            let summary: HakariBuilderSummary =
                toml::from_str(&format!("resolver = \"2\"\nplatforms = {platforms}\n"))
                    .expect("deserialized from TOML");
            let summary2 = summary
                .to_hakari_builder(graph)
                .expect("summary => builder conversion")
                .to_summary();
            assert_eq!(summary, summary2, "platforms are kept in the builder");

            let serialized = summary.to_string().expect("serialized to TOML");
            assert!(
                serialized.contains(expected),
                "serialized form:\n{serialized}\ncontains:\n{expected}"
            );
            let summary3: HakariBuilderSummary =
                toml::from_str(&serialized).expect("deserialized from TOML");
            assert_eq!(summary, summary3, "summary roundtrips");
        }
    }

    #[test]
    fn invalid_platforms_fail_to_deserialize() {
        let triple = "x86_64-unknown-linux-gnu";
        let cases = [
            (
                r#"{ triple = "x86_64-unknown-linux-gnu", flags = ["unix"] }"#,
                PlatformError::InvalidFlag {
                    triple: triple.to_owned(),
                    flag: "unix".to_owned(),
                    kind: CfgErrorKind::Builtin,
                },
            ),
            (
                r#"{ triple = "x86_64-unknown-linux-gnu", target-features = ["-avx2"] }"#,
                PlatformError::InvalidTargetFeature {
                    triple: triple.to_owned(),
                    feature: "-avx2".to_owned(),
                },
            ),
            (
                r#"{ triple = "my-target", custom-json = "{}" }"#,
                PlatformError::CustomPlatform {
                    triple: "my-target".to_owned(),
                },
            ),
            (
                r#"{ triple = "my-target", custom-cfg = "unix" }"#,
                PlatformError::CustomPlatform {
                    triple: "my-target".to_owned(),
                },
            ),
        ];
        for (platform, expected) in cases {
            let input = format!("resolver = \"2\"\nplatforms = [{platform}]\n");
            let summary_error = toml::from_str::<HakariBuilderSummary>(&input)
                .expect_err("an invalid platform is rejected in a summary");
            assert_eq!(summary_error.message(), expected.to_string());
            let config_error = input
                .parse::<HakariConfig>()
                .expect_err("an invalid platform is rejected in a config");
            assert_eq!(config_error.message(), expected.to_string());
        }
    }

    #[test]
    fn invalid_platform_set_in_code_is_rejected() {
        let triple = "x86_64-unknown-linux-gnu";
        let mut summary: HakariBuilderSummary =
            toml::from_str("resolver = \"2\"\n").expect("deserialized from TOML");
        summary.platforms = vec![PlatformSummary::new(triple).with_added_flags(["--cfg foo"])];
        let error = summary
            .to_hakari_builder(JsonFixture::metadata1().graph())
            .expect_err("an invalid platform is rejected");
        let FromSummaryError::Platform { error } = error else {
            panic!("expected Platform, found {error:?}");
        };
        assert_eq!(
            error,
            PlatformError::InvalidFlag {
                triple: triple.to_owned(),
                flag: "--cfg foo".to_owned(),
                kind: CfgErrorKind::InvalidName,
            },
        );
    }

    #[test]
    fn config_rejects_sequence() {
        let sequence = toml::Value::Array(vec!["workspace-hack".into(), "2".into()]);
        let error = sequence
            .try_into::<HakariConfig>()
            .expect_err("a sequence is rejected");
        assert_eq!(
            error.message(),
            "invalid type: sequence, expected struct HakariConfig",
        );
    }

    /// Tests that config locations while deserializing are reported correctly.
    #[test]
    fn config_error_locations() {
        let cases = [
            (
                "resolver = \"2\"\nexact-versions = \"yes\"\n",
                "line 2, column 18",
            ),
            (
                concat!(
                    "resolver = \"2\"\n",
                    "[registries]\n",
                    "my-registry = { indx = \"https://example.com/index\" }\n",
                ),
                "line 3, column 17",
            ),
            (
                concat!(
                    "resolver = \"2\"\n",
                    "platforms = [\n",
                    "  \"x86_64-unknown-linux-gnu\",\n",
                    "  { triple = \"x86_64-unknown-linux-gnu\", flags = [\"unix\"] },\n",
                    "]\n",
                ),
                "line 4, column 3",
            ),
            (
                concat!(
                    "resolver = \"2\"\n",
                    "[[platforms]]\n",
                    "triple = \"x86_64-unknown-linux-gnu\"\n",
                    "[[platforms]]\n",
                    "triple = \"x86_64-unknown-linux-gnu\"\n",
                    "target-features = [\"+sse2\"]\n",
                ),
                "line 4, column 1",
            ),
        ];
        for (input, location) in cases {
            let error = input
                .parse::<HakariConfig>()
                .expect_err("config is rejected");
            let rendered = error.to_string();
            assert_eq!(
                rendered.lines().next(),
                Some(format!("TOML parse error at {location}").as_str()),
                "location of the error for:\n{input}\nrendered as:\n{rendered}",
            );
        }
    }
}
