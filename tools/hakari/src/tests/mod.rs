// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Tests that run hakari on whole workspaces.
//!
//! Tests for a single module are in that module instead.

mod final_excludes;
pub(crate) mod helpers;
mod platform_features;
mod platform_options;
#[cfg(feature = "proptest1")]
mod random_workspaces;
mod shared_triples;
mod structural_excludes;
mod target_and_host;
mod top_level_lines;
