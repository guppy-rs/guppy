// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Code related to ensuring that `hakari` works properly.
//!
//! # Verification algorithm
//!
//! By default, Hakari runs in "generate mode": the goal of this mode is to update an existing
//! Hakari package's TOML. In this mode, the Hakari package is always omitted from
//! consideration and added to the omitted packages.
//!
//! In verify mode, the goal is to ensure that Cargo builds actually produce a unique set of
//! features for every third-party dependency. In this mode, instead of being omitted, the Hakari package is always *included*
//! in feature resolution (with default features), through the `features_only` argument to
//! [`CargoSet::new`](guppy::graph::cargo::CargoSet::new). If, in the result, the
//! [`output_map`](crate::Hakari::output_map) is empty, then features were unified.
//!
//! If [`UnifyTargetHost::None`](crate::UnifyTargetHost::None) is set,
//! verification lets a dependency have one set of features for the target, and
//! a different one for the host. The exception is version 1 of the Cargo
//! resolver. It turns on features for the target and the host together, so
//! verification still requires the two sets to be the same.
//!
//! [Structural excludes](Hakari::structural_excludes) can never be unified, so
//! verification skips them even if they are built with more than one feature
//! set.

#[cfg(feature = "cli-support")]
mod display;

#[cfg(feature = "cli-support")]
pub use display::VerifyErrorsDisplay;

use crate::{Hakari, HakariBuilder, explain::HakariExplain};
use guppy::PackageId;
use std::collections::BTreeSet;

impl<'g> HakariBuilder<'g> {
    /// Verify that `hakari` worked properly.
    ///
    /// Returns `Ok(())` if only one version of every third-party dependency was
    /// built, or a list of errors if at least one third-party dependency had
    /// more than one version built. (With
    /// [`UnifyTargetHost::None`](crate::UnifyTargetHost::None), a dependency
    /// can be built differently for the target and the host. See the module
    /// documentation for details.) [Structural
    /// excludes](Hakari::structural_excludes) are skipped.
    ///
    /// For more about how this works, see the documentation for the [`verify`](crate::verify)
    /// module.
    pub fn verify(mut self) -> Result<(), VerifyErrors<'g>> {
        self.verify_mode = true;
        // With `output_single_feature`, the output also has packages that are
        // only built in one way, and those aren't errors. So we turn the option
        // off, even if the caller turned it on.
        self.set_output_single_feature(false);
        let hakari = self.compute();
        if hakari.output_map.is_empty() {
            Ok(())
        } else {
            // Every package in the output still needs to be unified. That
            // includes a package whose features are different for the target
            // and the host, unless `UnifyTargetHost::None` allows the
            // difference.
            let dependency_ids = hakari
                .output_map
                .values()
                .flat_map(|packages| packages.keys().copied())
                .collect();
            Err(VerifyErrors {
                hakari: Box::new(hakari),
                dependency_ids,
            })
        }
    }
}

/// Context for errors returned by [`HakariBuilder::verify`].
///
/// For more about how verification works, see the documentation for the [`verify`](crate::verify)
/// module.
#[derive(Clone, Debug)]
#[non_exhaustive]
pub struct VerifyErrors<'g> {
    /// The Hakari instance used to compute the errors.
    ///
    /// This is a special "verify mode" instance; for more about it, see the documentation for the
    /// [`verify`](crate::verify) module.
    pub hakari: Box<Hakari<'g>>,

    /// The dependency package IDs that were built with more than one feature set.
    pub dependency_ids: BTreeSet<&'g PackageId>,
}

impl<'g> VerifyErrors<'g> {
    /// Returns individual verification errors as [`HakariExplain`] instances.
    pub fn errors<'a>(&'a self) -> impl ExactSizeIterator<Item = HakariExplain<'g, 'a>> + 'a {
        let hakari = &self.hakari;
        self.dependency_ids
            .iter()
            .copied()
            .map(move |id| HakariExplain::new(hakari, id).expect("package ID is from this graph"))
    }

    /// Returns a displayer for this instance.
    #[cfg(feature = "cli-support")]
    pub fn display<'verify>(&'verify self) -> VerifyErrorsDisplay<'g, 'verify> {
        VerifyErrorsDisplay::new(self)
    }
}

#[cfg(test)]
#[cfg(feature = "cli-support")]
mod cli_support_tests {
    use crate::summaries::{DEFAULT_CONFIG_PATH, HakariConfig};
    use guppy::MetadataCommand;

    /// Verify that this repo's `workspace-hack` works correctly.
    #[test]
    fn cargo_guppy_verify() {
        let graph = MetadataCommand::new()
            .build_graph()
            .expect("package graph built correctly");
        let config_path = graph.workspace().root().join(DEFAULT_CONFIG_PATH);
        let config_str = std::fs::read_to_string(&config_path)
            .unwrap_or_else(|err| panic!("could not read hakari config at {config_path}: {err}"));
        let config: HakariConfig = config_str.parse().unwrap_or_else(|err| {
            panic!("could not deserialize hakari config at {config_path}: {err}")
        });

        let builder = config.builder.to_hakari_builder(&graph).unwrap();
        if let Err(errs) = builder.verify() {
            panic!("verify failed: {}", errs.display());
        }
    }
}
