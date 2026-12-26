// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Serialized versions of platform and target features.
//!
//! Some users of `target-spec` may want to serialize and deserialize its data structures into, say,
//! TOML files. This module provides facilities for that.
//!
//! Summaries require the `summaries` feature to be enabled.

use crate::{CustomSource, Error, Platform, TargetFeatures, platform::has_debug_assertions};
use serde::{Deserialize, Serialize};
use std::{borrow::Cow, collections::BTreeSet};

impl Platform {
    /// Converts this `Platform` to a serializable form.
    ///
    /// Requires the `summaries` feature to be enabled.
    #[inline]
    pub fn to_summary(&self) -> PlatformSummary {
        PlatformSummary::from_platform(self)
    }
}

/// An owned, serializable version of [`Platform`].
///
/// This structure can be serialized and deserialized using `serde`.
///
/// Requires the `summaries` feature to be enabled.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "kebab-case")]
#[non_exhaustive]
pub struct PlatformSummary {
    /// The platform triple.
    pub triple: String,

    /// JSON for custom platforms.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub custom_json: Option<String>,

    /// `rustc --print=cfg` output for custom platforms.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub custom_cfg: Option<String>,

    /// The target features used.
    pub target_features: TargetFeaturesSummary,

    /// The flags enabled.
    ///
    /// Each flag should be a custom cfg in the format described in
    /// [`Cfg`](crate::Cfg). For example, in TOML:
    ///
    /// ```toml
    /// flags = ['foo', 'foo="bar"']
    /// ```
    ///
    /// [`to_platform`](Self::to_platform) doesn't check this. For example, it
    /// accepts `test-flag` without an error, even though it can't be matched
    /// against a `cfg()` expression.
    #[serde(skip_serializing_if = "BTreeSet::is_empty", default)]
    pub flags: BTreeSet<String>,

    /// Whether `cfg(debug_assertions)` evaluates to true.
    ///
    /// If this is `None`, it defaults to true, except for platforms with
    /// `custom_cfg`. For those, it depends on whether `custom_cfg` has
    /// `debug_assertions` in it.
    #[serde(skip_serializing_if = "Option::is_none", default)]
    pub debug_assertions: Option<bool>,
}

impl PlatformSummary {
    /// Creates a new `PlatformSummary` with the provided triple and default options.
    ///
    /// The default options are:
    ///
    /// * `custom_json` is set to `None`.
    /// * `custom_cfg` is set to `None`.
    /// * `target_features` is set to [`TargetFeaturesSummary::Unknown`].
    /// * `flags` is empty.
    /// * `debug_assertions` is set to `None`.
    pub fn new(triple_str: impl Into<String>) -> Self {
        Self {
            triple: triple_str.into(),
            custom_json: None,
            custom_cfg: None,
            target_features: TargetFeaturesSummary::Unknown,
            flags: BTreeSet::new(),
            debug_assertions: None,
        }
    }

    /// If this represents a custom platform, sets the target
    /// definition JSON for it.
    ///
    /// This clears any previously set `custom_cfg`, since only
    /// one custom platform source is allowed.
    ///
    /// For more about target definition JSON, see [Creating a
    /// custom
    /// target](https://docs.rust-embedded.org/embedonomicon/custom-target.html)
    /// in the Rust Embedonomicon.
    pub fn with_custom_json(mut self, custom_json: impl Into<String>) -> Self {
        self.custom_json = Some(custom_json.into());
        self.custom_cfg = None;
        self
    }

    /// If this represents a custom platform created from
    /// `rustc --print=cfg` output, sets that output.
    ///
    /// This clears any previously set `custom_json`, since only
    /// one custom platform source is allowed.
    pub fn with_custom_cfg(mut self, custom_cfg: impl Into<String>) -> Self {
        self.custom_cfg = Some(custom_cfg.into());
        self.custom_json = None;
        self
    }

    /// Sets the target features for this platform.
    pub fn with_target_features(mut self, target_features: TargetFeaturesSummary) -> Self {
        self.target_features = target_features;
        self
    }

    /// Adds flags for this platform.
    ///
    /// Each flag should be a custom cfg, such as `foo` or `foo="bar"`, in the
    /// format described in [`Cfg`](crate::Cfg). The strings aren't checked. For
    /// example, adding `foo=bar`, without quotes, doesn't report any errors,
    /// but doesn't make `cfg(foo = "bar")` true.
    pub fn with_added_flags(mut self, flags: impl IntoIterator<Item = impl Into<String>>) -> Self {
        self.flags.extend(flags.into_iter().map(|flag| flag.into()));
        self
    }

    /// Sets whether `cfg(debug_assertions)` evaluates to true.
    ///
    /// For more, see [`Platform::set_debug_assertions`].
    pub fn with_debug_assertions(mut self, debug_assertions: bool) -> Self {
        self.debug_assertions = Some(debug_assertions);
        self
    }

    /// Returns true if this summary is the same as the one that
    /// [`new`](Self::new) returns for its triple.
    ///
    /// A summary like this can also be written as a plain triple string.
    pub fn is_triple_only(&self) -> bool {
        let Self {
            triple: _,
            custom_json,
            custom_cfg,
            target_features,
            flags,
            debug_assertions,
        } = self;
        custom_json.is_none()
            && custom_cfg.is_none()
            && *target_features == TargetFeaturesSummary::Unknown
            && flags.is_empty()
            && debug_assertions.is_none()
    }

    /// Creates a new `PlatformSummary` instance from a platform.
    pub fn from_platform(platform: &Platform) -> Self {
        let (custom_json, custom_cfg) = match platform.custom_source() {
            None => (None, None),
            Some(CustomSource::Json(json)) => (Some(json.to_owned()), None),
            Some(CustomSource::Cfg(cfg_text)) => (None, Some(cfg_text.to_owned())),
        };
        // We use the deprecated `flags` method rather than `cfgs`, so that
        // invalid flags from a summary aren't lost when it's turned into a
        // platform and back.
        #[expect(deprecated)]
        let flags = platform.flags().map(|flag| flag.to_string()).collect();
        // Leave this out if `to_platform` would arrive at the same value
        // anyway, so that existing summaries don't change.
        let default_debug_assertions = custom_cfg.as_deref().is_none_or(has_debug_assertions);
        let debug_assertions = platform.debug_assertions();
        Self {
            triple: platform.triple_str().to_string(),
            custom_json,
            custom_cfg,
            target_features: TargetFeaturesSummary::new(platform.target_features()),
            flags,
            debug_assertions: (debug_assertions != default_debug_assertions)
                .then_some(debug_assertions),
        }
    }

    /// Converts `self` to a `Platform`.
    ///
    /// Returns an `Error` if the platform was unknown.
    pub fn to_platform(&self) -> Result<Platform, Error> {
        if self.custom_json.is_some() && self.custom_cfg.is_some() {
            return Err(Error::CustomPlatformCreate(
                crate::errors::CustomTripleCreateError::ConflictingCustomPlatformSources {
                    triple: self.triple.clone(),
                },
            ));
        }

        #[allow(unused_variables)] // in some feature branches, json/cfg aren't used
        let mut platform = if let Some(json) = &self.custom_json {
            #[cfg(not(feature = "custom"))]
            return Err(Error::CustomPlatformCreate(
                crate::errors::CustomTripleCreateError::CustomJsonUnavailable,
            ));

            #[cfg(feature = "custom")]
            Platform::new_custom(
                self.triple.to_owned(),
                json,
                self.target_features.to_target_features(),
            )?
        } else if let Some(cfg_text) = &self.custom_cfg {
            #[cfg(not(feature = "custom-cfg"))]
            return Err(Error::CustomPlatformCreate(
                crate::errors::CustomTripleCreateError::CustomCfgUnavailable,
            ));

            #[cfg(feature = "custom-cfg")]
            Platform::new_custom_cfg(
                self.triple.to_owned(),
                cfg_text,
                self.target_features.to_target_features(),
            )?
        } else {
            Platform::new(
                self.triple.to_owned(),
                self.target_features.to_target_features(),
            )?
        };

        // We call the deprecated `add_flags` rather than `add_cfgs` so that
        // summaries with invalid flags, such as `test-flag`, still load.
        #[expect(deprecated)]
        platform.add_flags(self.flags.iter().cloned());
        if let Some(debug_assertions) = self.debug_assertions {
            platform.set_debug_assertions(debug_assertions);
        }
        Ok(platform)
    }
}

/// An owned, serializable version of [`TargetFeatures`].
///
/// This type can be serialized and deserialized using `serde`.
///
/// Requires the `summaries` feature to be enabled.
#[derive(Clone, Debug, Eq, PartialEq)]
#[non_exhaustive]
#[derive(Default)]
pub enum TargetFeaturesSummary {
    /// The target features are unknown.
    ///
    /// This is the default.
    #[default]
    Unknown,
    /// Only match the specified features.
    Features(BTreeSet<String>),
    /// Match all features.
    All,
}

impl TargetFeaturesSummary {
    /// Creates a new `TargetFeaturesSummary` from a `TargetFeatures`.
    pub fn new(target_features: &TargetFeatures) -> Self {
        match target_features {
            TargetFeatures::Unknown => TargetFeaturesSummary::Unknown,
            TargetFeatures::Features(features) => TargetFeaturesSummary::Features(
                features.iter().map(|feature| feature.to_string()).collect(),
            ),
            TargetFeatures::All => TargetFeaturesSummary::All,
        }
    }

    /// Converts `self` to a `TargetFeatures` instance.
    pub fn to_target_features(&self) -> TargetFeatures {
        match self {
            TargetFeaturesSummary::Unknown => TargetFeatures::Unknown,
            TargetFeaturesSummary::All => TargetFeatures::All,
            TargetFeaturesSummary::Features(features) => {
                let features = features
                    .iter()
                    .map(|feature| Cow::Owned(feature.clone()))
                    .collect();
                TargetFeatures::Features(features)
            }
        }
    }
}

mod platform_impl {
    use super::*;
    use serde::{
        Deserializer,
        de::{self, MapAccess, Visitor, value::MapAccessDeserializer},
    };
    use std::fmt;

    impl<'de> Deserialize<'de> for PlatformSummary {
        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where
            D: Deserializer<'de>,
        {
            deserializer.deserialize_any(PlatformSummaryVisitor)
        }
    }

    // This is a hand-written visitor and not serde(untagged) for better error
    // messages.
    struct PlatformSummaryVisitor;

    impl<'de> Visitor<'de> for PlatformSummaryVisitor {
        type Value = PlatformSummary;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a platform (a triple string or a table with a `triple` key)")
        }

        fn visit_str<E>(self, triple: &str) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            validate_triple(triple)?;
            Ok(PlatformSummary::new(triple))
        }

        fn visit_map<A>(self, map: A) -> Result<Self::Value, A::Error>
        where
            A: MapAccess<'de>,
        {
            let PlatformSummaryTable {
                triple,
                custom_json,
                custom_cfg,
                target_features,
                flags,
                debug_assertions,
            } = PlatformSummaryTable::deserialize(MapAccessDeserializer::new(map))?;
            validate_triple(&triple)?;
            Ok(PlatformSummary {
                triple,
                custom_json,
                custom_cfg,
                target_features,
                flags,
                debug_assertions,
            })
        }
    }

    fn validate_triple<E: de::Error>(triple: &str) -> Result<(), E> {
        if triple.is_empty() {
            return Err(E::custom("a platform triple cannot be empty"));
        }
        Ok(())
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "kebab-case", deny_unknown_fields)]
    struct PlatformSummaryTable {
        triple: String,
        #[serde(default)]
        custom_json: Option<String>,
        #[serde(default)]
        custom_cfg: Option<String>,
        #[serde(default)]
        target_features: TargetFeaturesSummary,
        #[serde(default)]
        flags: BTreeSet<String>,
        #[serde(default)]
        debug_assertions: Option<bool>,
    }
}

mod target_features_impl {
    use super::*;
    use serde::{
        Deserializer, Serializer,
        de::{self, SeqAccess, Unexpected, Visitor, value::SeqAccessDeserializer},
    };
    use std::fmt;

    impl Serialize for TargetFeaturesSummary {
        fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
        where
            S: Serializer,
        {
            match self {
                TargetFeaturesSummary::Unknown => "unknown".serialize(serializer),
                TargetFeaturesSummary::All => "all".serialize(serializer),
                TargetFeaturesSummary::Features(features) => features.serialize(serializer),
            }
        }
    }

    impl<'de> Deserialize<'de> for TargetFeaturesSummary {
        fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
        where
            D: Deserializer<'de>,
        {
            deserializer.deserialize_any(TargetFeaturesSummaryVisitor)
        }
    }

    // This is a hand-written visitor and not serde(untagged) for better error
    // messages.
    struct TargetFeaturesSummaryVisitor;

    impl<'de> Visitor<'de> for TargetFeaturesSummaryVisitor {
        type Value = TargetFeaturesSummary;

        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(r#""unknown", "all", or a list of target features such as ["sse2"]"#)
        }

        fn visit_str<E>(self, target_features: &str) -> Result<Self::Value, E>
        where
            E: de::Error,
        {
            match target_features {
                "unknown" => Ok(TargetFeaturesSummary::Unknown),
                "all" => Ok(TargetFeaturesSummary::All),
                other => Err(E::invalid_value(Unexpected::Str(other), &self)),
            }
        }

        fn visit_seq<A>(self, seq: A) -> Result<Self::Value, A::Error>
        where
            A: SeqAccess<'de>,
        {
            let features = BTreeSet::deserialize(SeqAccessDeserializer::new(seq))?;
            Ok(TargetFeaturesSummary::Features(features))
        }
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::vec_init_then_push)]

    use super::*;

    #[test]
    fn platform_deserialize_valid() {
        // Need a wrapper because of TOML restrictions
        #[derive(Debug, Deserialize, Serialize, Eq, PartialEq)]
        struct Wrapper {
            platform: PlatformSummary,
        }

        let mut valid = vec![];
        valid.push((
            r#"platform = "x86_64-unknown-linux-gnu""#,
            PlatformSummary {
                triple: "x86_64-unknown-linux-gnu".into(),
                custom_json: None,
                custom_cfg: None,
                target_features: TargetFeaturesSummary::Unknown,
                flags: BTreeSet::new(),
                debug_assertions: None,
            },
        ));
        valid.push((
            r#"platform = { triple = "x86_64-unknown-linux-gnu" }"#,
            PlatformSummary {
                triple: "x86_64-unknown-linux-gnu".into(),
                custom_json: None,
                custom_cfg: None,
                target_features: TargetFeaturesSummary::Unknown,
                flags: BTreeSet::new(),
                debug_assertions: None,
            },
        ));
        valid.push((
            r#"platform = { triple = "x86_64-unknown-linux-gnu", target-features = "unknown" }"#,
            PlatformSummary {
                triple: "x86_64-unknown-linux-gnu".into(),
                custom_json: None,
                custom_cfg: None,
                target_features: TargetFeaturesSummary::Unknown,
                flags: BTreeSet::new(),
                debug_assertions: None,
            },
        ));
        valid.push((
            r#"platform = { triple = "x86_64-unknown-linux-gnu", target-features = "all" }"#,
            PlatformSummary {
                triple: "x86_64-unknown-linux-gnu".into(),
                custom_json: None,
                custom_cfg: None,
                target_features: TargetFeaturesSummary::All,
                flags: BTreeSet::new(),
                debug_assertions: None,
            },
        ));
        valid.push((
            r#"platform = { triple = "x86_64-unknown-linux-gnu", target-features = [] }"#,
            PlatformSummary {
                triple: "x86_64-unknown-linux-gnu".into(),
                custom_json: None,
                custom_cfg: None,
                target_features: TargetFeaturesSummary::Features(BTreeSet::new()),
                flags: BTreeSet::new(),
                debug_assertions: None,
            },
        ));

        let custom_json = r#"{"arch":"x86_64","target-pointer-width":"64","llvm-target":"x86_64-unknown-haiku","data-layout":"e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-f80:128-n8:16:32:64-S128","os":"haiku","abi":null,"env":null,"vendor":null,"target-family":["unix"],"target-endian":"little","min-atomic-width":null,"max-atomic-width":64,"panic-strategy":"unwind"}"#;
        let toml = format!(
            r#"platform = {{ triple = "x86_64-unknown-haiku", custom-json = '{custom_json}' }}"#
        );

        valid.push((
            &toml,
            PlatformSummary {
                triple: "x86_64-unknown-haiku".into(),
                custom_json: Some(custom_json.to_owned()),
                custom_cfg: None,
                target_features: TargetFeaturesSummary::Unknown,
                flags: BTreeSet::new(),
                debug_assertions: None,
            },
        ));

        let custom_json_pretty = indoc::indoc! {r#"
            {
              "arch": "x86_64",
              "cpu": "x86-64",
              "data-layout": "e-m:e-p270:32:32-p271:32:32-p272:64:64-i64:64-i128:128-f80:128-n8:16:32:64-S128",
              "dynamic-linking": true,
              "env": "gnu",
              "executables": true,
              "features": "+sse2,+fxsr",
              "linker-flavor": "gnu-cc",
              "llvm-target": "x86_64-unknown-linux-gnu",
              "max-atomic-width": 64,
              "os": "linux",
              "target-family": [
                "unix"
              ],
              "target-pointer-width": 64
            }
        "#};
        let toml_json_pretty = format!(
            "[platform]\n\
             triple = \"my-custom-x86_64\"\n\
             custom-json = '''\n\
             {custom_json_pretty}'''"
        );
        valid.push((
            &toml_json_pretty,
            PlatformSummary {
                triple: "my-custom-x86_64".into(),
                custom_json: Some(custom_json_pretty.to_owned()),
                custom_cfg: None,
                target_features: TargetFeaturesSummary::Unknown,
                flags: BTreeSet::new(),
                debug_assertions: None,
            },
        ));

        let mut flags = BTreeSet::new();
        flags.insert("cargo_web".to_owned());
        valid.push((
            r#"platform = { triple = "x86_64-unknown-linux-gnu", flags = ["cargo_web"] }"#,
            PlatformSummary {
                triple: "x86_64-unknown-linux-gnu".into(),
                custom_json: None,
                custom_cfg: None,
                target_features: TargetFeaturesSummary::Unknown,
                flags,
                debug_assertions: None,
            },
        ));

        let custom_cfg = indoc::indoc! {r#"
            panic="unwind"
            target_arch="x86_64"
            target_endian="little"
            target_env="gnu"
            target_family="unix"
            target_os="linux"
            target_pointer_width="64"
            target_vendor="unknown"
        "#};
        let toml_cfg = format!(
            "[platform]\n\
             triple = \"my-custom-linux\"\n\
             custom-cfg = '''\n\
             {custom_cfg}'''"
        );
        valid.push((
            &toml_cfg,
            PlatformSummary {
                triple: "my-custom-linux".into(),
                custom_json: None,
                custom_cfg: Some(custom_cfg.to_owned()),
                target_features: TargetFeaturesSummary::Unknown,
                flags: BTreeSet::new(),
                debug_assertions: None,
            },
        ));

        for (input, expected) in valid {
            let actual: Wrapper =
                toml::from_str(input).unwrap_or_else(|err| panic!("input {input} is valid: {err}"));
            assert_eq!(actual.platform, expected, "for input: {input}");

            // Serialize and deserialize again.
            let serialized = toml::to_string(&actual).expect("serialized correctly");
            let actual_2: Wrapper = toml::from_str(&serialized)
                .unwrap_or_else(|err| panic!("serialized input: {input} is valid: {err}"));
            assert_eq!(actual, actual_2, "for input: {input}");

            if actual.platform.custom_json.is_none() && actual.platform.custom_cfg.is_none() {
                let platform = actual
                    .platform
                    .to_platform()
                    .unwrap_or_else(|err| panic!("for input {input}, platform is valid: {err}"));
                assert_eq!(platform.custom_source(), None, "for input: {input}");
            }

            // Check that custom JSON functionality works.
            if actual.platform.custom_json.is_some() {
                #[cfg(feature = "custom")]
                {
                    let platform = actual
                        .platform
                        .to_platform()
                        .expect("custom platform parsed successfully");
                    assert!(platform.is_custom(), "this is a custom platform");
                    assert_eq!(
                        platform.custom_source(),
                        Some(CustomSource::Json(
                            actual
                                .platform
                                .custom_json
                                .as_deref()
                                .expect("checked above")
                        )),
                        "for input: {input}"
                    );
                    assert_eq!(platform.to_summary(), actual.platform, "for input: {input}");
                    assert_eq!(
                        platform
                            .to_summary()
                            .to_platform()
                            .expect("summary round-trips"),
                        platform,
                        "for input: {input}"
                    );
                }

                #[cfg(not(feature = "custom"))]
                {
                    use crate::errors::CustomTripleCreateError;

                    let error = actual
                        .platform
                        .to_platform()
                        .expect_err("custom platforms are disabled");
                    assert!(matches!(
                        error,
                        Error::CustomPlatformCreate(CustomTripleCreateError::CustomJsonUnavailable)
                    ));
                }
            }

            // Check that custom cfg functionality works.
            if actual.platform.custom_cfg.is_some() {
                #[cfg(feature = "custom-cfg")]
                {
                    let platform = actual
                        .platform
                        .to_platform()
                        .expect("custom cfg platform parsed successfully");
                    assert!(platform.is_custom(), "this is a custom platform");
                    assert_eq!(
                        platform.custom_source(),
                        Some(CustomSource::Cfg(
                            actual
                                .platform
                                .custom_cfg
                                .as_deref()
                                .expect("checked above")
                        )),
                        "for input: {input}"
                    );
                    assert_eq!(platform.to_summary(), actual.platform, "for input: {input}");
                }

                #[cfg(not(feature = "custom-cfg"))]
                {
                    use crate::errors::CustomTripleCreateError;

                    let error = actual
                        .platform
                        .to_platform()
                        .expect_err("custom cfg platforms are disabled");
                    assert!(matches!(
                        error,
                        Error::CustomPlatformCreate(CustomTripleCreateError::CustomCfgUnavailable)
                    ));
                }
            }
        }
    }

    #[test]
    fn is_triple_only() {
        let triple_only = PlatformSummary::new("x86_64-unknown-linux-gnu");
        assert!(triple_only.is_triple_only());

        for summary in [
            triple_only.clone().with_custom_json("{}"),
            triple_only.clone().with_custom_cfg("unix"),
            triple_only
                .clone()
                .with_target_features(TargetFeaturesSummary::Features(BTreeSet::new())),
            triple_only.clone().with_added_flags(["foo"]),
            triple_only.with_debug_assertions(true),
        ] {
            assert!(!summary.is_triple_only(), "for {summary:?}");
        }
    }

    #[test]
    fn debug_assertions_roundtrip() {
        for (debug_assertions, expected) in [(true, None), (false, Some(false))] {
            let mut platform = Platform::new("x86_64-unknown-linux-gnu", TargetFeatures::Unknown)
                .expect("platform is known");
            platform.set_debug_assertions(debug_assertions);

            let summary = platform.to_summary();
            assert_eq!(summary.debug_assertions, expected);
            assert_eq!(summary.to_platform().expect("platform is known"), platform);
        }

        let summary: PlatformSummary =
            toml::from_str("triple = \"x86_64-unknown-linux-gnu\"\ndebug-assertions = false\n")
                .expect("summary is valid");
        assert_eq!(
            summary,
            PlatformSummary::new("x86_64-unknown-linux-gnu").with_debug_assertions(false)
        );
    }

    #[cfg(feature = "custom-cfg")]
    #[test]
    fn custom_cfg_debug_assertions_roundtrip() {
        let cfg_text = indoc::indoc! {r#"
            target_arch="x86_64"
            target_endian="little"
            target_family="unix"
            target_os="linux"
            target_pointer_width="64"
            panic="unwind"
        "#};
        let with_debug_assertions = format!("debug_assertions\n{cfg_text}");
        for (cfg_text, default) in [(cfg_text, false), (with_debug_assertions.as_str(), true)] {
            for debug_assertions in [false, true] {
                let mut platform =
                    Platform::new_custom_cfg("my-target", cfg_text, TargetFeatures::Unknown)
                        .expect("cfg is valid");
                assert_eq!(platform.debug_assertions(), default);
                platform.set_debug_assertions(debug_assertions);

                let summary = platform.to_summary();
                assert_eq!(
                    summary.debug_assertions,
                    (debug_assertions != default).then_some(debug_assertions),
                );
                assert_eq!(summary.to_platform().expect("cfg is valid"), platform);
            }
        }
    }

    #[test]
    fn invalid_flags_are_preserved() {
        let input = indoc::indoc! {r#"
            triple = "x86_64-unknown-linux-gnu"
            target-features = "unknown"
            flags = ["foo=\"bar\"", "foo=bar", "test-flag", "unix"]
        "#};
        let summary: PlatformSummary = toml::from_str(input).expect("summary is valid");
        let platform = summary.to_platform().expect("platform is known");

        let cfgs: Vec<_> = platform.cfgs().cloned().collect();
        assert_eq!(cfgs, [r#"foo="bar""#.parse().expect("cfg is valid")]);
        assert_eq!(platform.to_summary(), summary);
    }

    #[test]
    fn platform_deserialize_errors() {
        #[derive(Debug, Deserialize)]
        struct Wrapper {
            #[allow(dead_code)]
            platform: PlatformSummary,
        }

        for (input, expected) in [
            (r#"platform = """#, "a platform triple cannot be empty"),
            (
                r#"platform = { triple = "" }"#,
                "a platform triple cannot be empty",
            ),
            (
                r#"platform = { target-features = [] }"#,
                "missing field `triple`",
            ),
            (
                r#"platform = { tripel = "x86_64-unknown-linux-gnu" }"#,
                "unknown field `tripel`",
            ),
            (
                r#"platform = { triple = "x86_64-unknown-linux-gnu", target-feature = ["sse2"] }"#,
                "unknown field `target-feature`",
            ),
            (
                r#"platform = { triple = "x86_64-unknown-linux-gnu", target-features = "bogus" }"#,
                r#"invalid value: string "bogus", expected "unknown", "all", or a list"#,
            ),
            (
                "platform = 5",
                "expected a platform (a triple string or a table with a `triple` key)",
            ),
            (
                r#"platform = ["x86_64-unknown-linux-gnu"]"#,
                "expected a platform (a triple string or a table with a `triple` key)",
            ),
        ] {
            let message = toml::from_str::<Wrapper>(input)
                .expect_err("input rejected")
                .to_string();
            assert!(
                message.contains(expected),
                "for input {input}: error `{message}` contains `{expected}`",
            );
        }
    }

    #[derive(Debug, Deserialize, Eq, PartialEq)]
    #[serde(rename_all = "kebab-case")]
    struct TargetFeaturesWrapper {
        target_features: TargetFeaturesSummary,
    }

    #[test]
    fn target_features_deserialize_valid() {
        fn features(names: &[&str]) -> TargetFeaturesSummary {
            TargetFeaturesSummary::Features(names.iter().map(|name| name.to_string()).collect())
        }

        // Each value in this list is written the same way in TOML and JSON, so
        // we don't need to define separate serializations for each.
        for (value, target_features) in [
            (r#""unknown""#, TargetFeaturesSummary::Unknown),
            (r#""all""#, TargetFeaturesSummary::All),
            (r#""\u0061ll""#, TargetFeaturesSummary::All),
            ("[]", features(&[])),
            (r#"["sse2"]"#, features(&["sse2"])),
            (r#"["\u0073se2"]"#, features(&["sse2"])),
            (r#"["sse2", "avx", "sse2"]"#, features(&["avx", "sse2"])),
            (
                r#"["all", "unknown", ""]"#,
                features(&["", "all", "unknown"]),
            ),
        ] {
            let expected = TargetFeaturesWrapper { target_features };

            let toml = format!("target-features = {value}");
            let actual: TargetFeaturesWrapper =
                toml::from_str(&toml).unwrap_or_else(|err| panic!("input {toml} is valid: {err}"));
            assert_eq!(actual, expected, "for input: {toml}");

            let json = format!(r#"{{ "target-features": {value} }}"#);
            let actual: TargetFeaturesWrapper = serde_json::from_str(&json)
                .unwrap_or_else(|err| panic!("input {json} is valid: {err}"));
            assert_eq!(actual, expected, "for input: {json}");

            // Also check going through `serde_json::Value`, which passes in
            // owned strings.
            let json_value: serde_json::Value =
                serde_json::from_str(&json).expect("input is valid JSON");
            let actual: TargetFeaturesWrapper = serde_json::from_value(json_value)
                .unwrap_or_else(|err| panic!("JSON value {json} is valid: {err}"));
            assert_eq!(actual, expected, "for JSON value: {json}");
        }
    }

    #[test]
    fn target_features_deserialize_errors() {
        const EXPECTED: &str =
            r#"expected "unknown", "all", or a list of target features such as ["sse2"]"#;

        for (value, expected) in [
            (
                r#""sse2""#,
                format!(r#"invalid value: string "sse2", {EXPECTED}"#),
            ),
            (r#""""#, format!(r#"invalid value: string "", {EXPECTED}"#)),
            (
                r#""All""#,
                format!(r#"invalid value: string "All", {EXPECTED}"#),
            ),
            ("5", format!("invalid type: integer `5`, {EXPECTED}")),
            ("true", format!("invalid type: boolean `true`, {EXPECTED}")),
            ("{}", format!("invalid type: map, {EXPECTED}")),
            (
                r#"["sse2", 5]"#,
                "invalid type: integer `5`, expected a string".to_owned(),
            ),
            (
                r#"[["sse2"]]"#,
                "invalid type: sequence, expected a string".to_owned(),
            ),
        ] {
            let toml = format!("target-features = {value}");
            let message = toml::from_str::<TargetFeaturesWrapper>(&toml)
                .expect_err("TOML input rejected")
                .to_string();
            assert!(
                message.contains(&expected),
                "for input {toml}: error `{message}` contains `{expected}`",
            );

            let json = format!(r#"{{ "target-features": {value} }}"#);
            let message = serde_json::from_str::<TargetFeaturesWrapper>(&json)
                .expect_err("JSON input rejected")
                .to_string();
            assert!(
                message.contains(&expected),
                "for input {json}: error `{message}` contains `{expected}`",
            );
        }
    }
}

#[cfg(all(test, feature = "proptest1"))]
mod proptests {
    use super::*;
    use crate::{Cfg, CfgKeyValue, CfgName};
    use proptest::{
        collection::{btree_set, vec},
        prelude::*,
    };
    use std::collections::HashSet;

    fn name_or_key_value_strategy() -> impl Strategy<Value = Cfg> {
        let value = prop_oneof!["[a-c]", any::<String>()];
        prop_oneof![
            "[a-c]{1,2}".prop_map(|name| Cfg::Name(CfgName::new(name).expect("name is valid"))),
            ("[a-c]{1,2}", value).prop_filter_map("value is valid", |(key, value)| {
                CfgKeyValue::new(key, value).ok().map(Cfg::KeyValue)
            }),
        ]
    }

    proptest! {
        #[test]
        fn summary_roundtrip_with_cfgs(
            mut platform in Platform::strategy(any::<TargetFeatures>()),
            cfgs in btree_set(name_or_key_value_strategy(), 0..6),
            other_flags in vec(any::<String>(), 0..3),
            debug_assertions in any::<bool>(),
        ) {
            platform.set_debug_assertions(debug_assertions);
            platform.add_cfgs(cfgs.iter().cloned());
            #[expect(deprecated)]
            platform.add_flags(other_flags);

            let serialized =
                toml::ser::to_string(&platform.to_summary()).expect("serialization succeeded");
            let deserialized: PlatformSummary =
                toml::from_str(&serialized).expect("deserialization succeeded");
            let platform2 = deserialized
                .to_platform()
                .expect("conversion to Platform succeeded");

            prop_assert_eq!(&platform, &platform2);
            let cfgs2: BTreeSet<_> = platform2.cfgs().cloned().collect();
            prop_assert!(cfgs.is_subset(&cfgs2), "{:?} is a subset of {:?}", cfgs, cfgs2);
        }

        #[test]
        fn summary_roundtrip(platform in Platform::strategy(any::<TargetFeatures>())) {
            let summary = PlatformSummary::from_platform(&platform);
            let serialized = toml::ser::to_string(&summary).expect("serialization succeeded");

            let deserialized: PlatformSummary = toml::from_str(&serialized).expect("deserialization succeeded");
            assert_eq!(summary, deserialized, "summary and deserialized should match");
            let platform2 = deserialized.to_platform().expect("conversion to Platform succeeded");

            assert_eq!(platform.triple_str(), platform2.triple_str(), "triples match");
            assert_eq!(platform.target_features(), platform2.target_features(), "target features match");
            assert_eq!(platform.cfgs().collect::<HashSet<_>>(), platform2.cfgs().collect::<HashSet<_>>(), "cfgs match");
        }
    }
}
