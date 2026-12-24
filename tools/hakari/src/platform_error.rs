// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

#[cfg(feature = "cli-support")]
use guppy::platform::PlatformSummary;
use guppy::{
    errors::CfgErrorKind,
    platform::{Cfg, Platform, TargetFeatures},
};
use thiserror::Error;

/// The error returned when hakari can't use a platform that you've configured.
#[derive(Clone, Debug, Eq, PartialEq, Error)]
#[non_exhaustive]
pub enum PlatformError {
    /// One of a platform's flags isn't a valid [`Cfg`].
    #[error(
        "platform `{triple}` has invalid flag `{flag}`: `flags` can only have custom cfgs, \
         written without `--cfg`, such as `my_flag` or `my_key=\"value\"` ({kind}); set \
         target features through `target-features`, and debug assertions through \
         `debug-assertions`"
    )]
    InvalidFlag {
        /// The platform's triple.
        triple: String,
        /// The invalid flag.
        flag: String,
        /// The reason the flag is invalid.
        kind: CfgErrorKind,
    },

    /// One of a platform's target features isn't a feature name such as `avx2`.
    ///
    /// Hakari doesn't check that rustc has a feature with that name, because
    /// the set of target features depends on the version of rustc.
    #[error(
        "platform `{triple}` has invalid target feature `{feature}`: `target-features` must be \
         a list with the name of every target feature that's on, such as `sse2`, without `+` or \
         `-`, or the string \"all\" or \"unknown\" instead of a list (to see which target \
         features are on, run `rustc --print=cfg` with your `--target` and `-C` options)"
    )]
    InvalidTargetFeature {
        /// The platform's triple.
        triple: String,
        /// The invalid target feature.
        feature: String,
    },

    /// One of the platforms is a custom platform, which hakari doesn't
    /// currently support.
    #[error(
        "platform `{triple}` is a custom platform, and hakari doesn't support custom \
         platforms: use a built-in target triple, without `custom-json` or `custom-cfg`"
    )]
    CustomPlatform {
        /// The platform's triple.
        triple: String,
    },
}

impl PlatformError {
    pub(crate) fn check_platform(platform: &Platform) -> Result<(), Self> {
        if platform.is_custom() {
            return Err(PlatformError::CustomPlatform {
                triple: platform.triple_str().to_owned(),
            });
        }
        // We use the deprecated `flags` method rather than `cfgs`, because it
        // includes invalid flags. If we didn't check for those, they'd be
        // silently ignored.
        #[expect(deprecated)]
        let flags = platform.flags();
        Self::check_options(platform.triple_str(), platform.target_features(), flags)
    }

    #[cfg(feature = "cli-support")]
    pub(crate) fn check_summary(platform: &PlatformSummary) -> Result<(), Self> {
        if platform.custom_json.is_some() || platform.custom_cfg.is_some() {
            return Err(PlatformError::CustomPlatform {
                triple: platform.triple.clone(),
            });
        }
        Self::check_options(
            &platform.triple,
            &platform.target_features.to_target_features(),
            platform.flags.iter().map(|flag| flag.as_str()),
        )
    }

    fn check_options<'a, I>(
        triple: &str,
        target_features: &TargetFeatures,
        flags: I,
    ) -> Result<(), Self>
    where
        I: IntoIterator<Item = &'a str>,
    {
        for flag in flags {
            if let Err(error) = flag.parse::<Cfg>() {
                return Err(PlatformError::InvalidFlag {
                    triple: triple.to_owned(),
                    flag: flag.to_owned(),
                    kind: error.kind().clone(),
                });
            }
        }
        if let TargetFeatures::Features(features) = target_features {
            for feature in features {
                if !is_target_feature_name(feature) {
                    return Err(PlatformError::InvalidTargetFeature {
                        triple: triple.to_owned(),
                        feature: feature.clone().into_owned(),
                    });
                }
            }
        }
        Ok(())
    }
}

/// Returns true if `name` could be the name of a target feature.
///
/// Unlike cfg names, target features don't have to be identifiers. For example,
/// `sse4.1`, `crt-static` and `32s` are all target features.
fn is_target_feature_name(name: &str) -> bool {
    // These are only valid in place of the list.
    if ["all", "unknown"].contains(&name) {
        return false;
    }
    name.starts_with(|c: char| c.is_ascii_alphanumeric())
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-.".contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_feature_names() {
        for name in ["sse2", "sse4.1", "crt-static", "32s", "tail_call"] {
            assert!(is_target_feature_name(name), "{name:?} is valid");
        }
        for name in [
            "",
            " sse2",
            "+sse2",
            "-sse2",
            "sse2,avx",
            "\"sse2\"",
            "target_feature=\"sse2\"",
            "all",
            "unknown",
        ] {
            assert!(!is_target_feature_name(name), "{name:?} is invalid");
        }
    }
}
