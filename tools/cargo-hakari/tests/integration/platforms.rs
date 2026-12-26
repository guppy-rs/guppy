// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use crate::helpers::{cargo_hakari, redact_workspace, temp_workspace};
use camino::Utf8PathBuf;
use camino_tempfile::Utf8TempDir;
use snapbox::{Data, assert_data_eq, file};
use std::fs;

const PLAIN_AND_FLAG: &str = r#"[
    "x86_64-unknown-linux-gnu",
    { triple = "x86_64-unknown-linux-gnu", flags = ["my_flag"] },
]"#;

#[test]
fn plain_and_flag_share_a_section() {
    assert_hakari_section(
        PLAIN_AND_FLAG,
        file!["snapshots/platforms/plain_and_flag_share_a_section.txt"],
    );
}

#[test]
fn target_feature_dependency_excluded_when_not_listed() {
    assert_hakari_section(
        r#"[{ triple = "x86_64-unknown-linux-gnu", target-features = ["sse2"] }]"#,
        file!["snapshots/platforms/target_feature_dependency_excluded_when_not_listed.txt"],
    );
}

#[test]
fn explain_shows_platform_options() {
    let workspace = PlatformWorkspace::new(
        r#"[
            "x86_64-unknown-linux-gnu",
            { triple = "x86_64-unknown-linux-gnu", target-features = [] },
            { triple = "x86_64-unknown-linux-gnu", target-features = "all" },
            { triple = "x86_64-unknown-linux-gnu", target-features = ["avx2", "sse2"], flags = ["my_flag", 'my_key="value"'] },
        ]"#,
    );
    workspace.generate_and_verify();
    cargo_hakari(&workspace.root())
        .args(["explain", "avx2-dep"])
        .assert()
        .code(0)
        .stderr_eq(file![
            "snapshots/platforms/explain_shows_platform_options.txt"
        ]);
}

#[test]
fn verify_failure_shows_platform_options() {
    let workspace = PlatformWorkspace::new(PLAIN_AND_FLAG);
    cargo_hakari(&workspace.root())
        .with_assert(redact_workspace(workspace.dir.path()))
        .arg("verify")
        .assert()
        .code(1)
        .stderr_eq(file![
            "snapshots/platforms/verify_failure_shows_platform_options.txt"
        ]);
}

#[test]
fn flag_with_cfg_prefix_is_rejected() {
    assert_config_error(
        r#"{ triple = "x86_64-unknown-linux-gnu", flags = ["--cfg tracing_unstable"] }"#,
        file!["snapshots/platforms/flag_with_cfg_prefix_is_rejected.txt"],
    );
}

#[test]
fn target_features_with_plus_are_rejected() {
    assert_config_error(
        r#"{ triple = "x86_64-unknown-linux-gnu", target-features = ["+sse2,+avx"] }"#,
        file!["snapshots/platforms/target_features_with_plus_are_rejected.txt"],
    );
}

#[test]
fn unknown_triple_is_rejected() {
    assert_config_error(
        r#"{ triple = "my-target" }"#,
        file!["snapshots/platforms/unknown_triple_is_rejected.txt"],
    );
}

#[track_caller]
fn assert_hakari_section(platforms: &str, expected: Data) {
    let workspace = PlatformWorkspace::new(platforms);
    workspace.generate_and_verify();
    assert_data_eq!(workspace.hakari_section(), expected.raw());
}

#[track_caller]
fn assert_config_error(platform: &str, expected: Data) {
    let workspace = PlatformWorkspace::new(&format!(
        "[\n    \"x86_64-unknown-linux-gnu\",\n    {platform},\n]"
    ));
    cargo_hakari(&workspace.root())
        .with_assert(redact_workspace(workspace.dir.path()))
        .arg("generate")
        .assert()
        .code(1)
        .stderr_eq(expected);
}

/// A temporary workspace where each third-party dependency is behind a `cfg()`
/// condition.
///
/// The members `one` and `two` both depend on two packages, which are outside
/// the workspace so that hakari treats them as third-party:
///
/// * `flag-dep`, behind `cfg(my_flag)`.
/// * `avx2-dep`, behind `cfg(target_feature = "avx2")`.
///
/// Only `two` turns on the `extra` feature of each dependency, so `one` and
/// `two` build them with different features. This means that the
/// `workspace-hack` lists each dependency that hakari thinks they build.
// TODO: Consider moving this to a more central location?
struct PlatformWorkspace {
    dir: Utf8TempDir,
}

impl PlatformWorkspace {
    fn new(platforms: &str) -> Self {
        const WORKSPACE_HACK: &str = r#"
[package]
name = "workspace-hack"
version = "0.1.0"
edition = "2021"

### BEGIN HAKARI SECTION
### END HAKARI SECTION
"#;
        let dep = |name| {
            format!(
                r#"
[package]
name = "{name}"
version = "0.1.0"
edition = "2021"

[features]
extra = []
"#
            )
        };
        let member = |name, features| {
            format!(
                r#"
[package]
name = "{name}"
version = "0.1.0"
edition = "2021"

[target.'cfg(my_flag)'.dependencies]
flag-dep = {{ path = "../../flag-dep", features = {features} }}

[target.'cfg(target_feature = "avx2")'.dependencies]
avx2-dep = {{ path = "../../avx2-dep", features = {features} }}
"#
            )
        };
        let hakari_toml = format!(
            "hakari-package = \"workspace-hack\"\nresolver = \"2\"\n\
             dep-format-version = \"4\"\nplatforms = {platforms}\n"
        );

        let dir = temp_workspace(&[
            ("flag-dep/Cargo.toml", &dep("flag-dep")),
            ("flag-dep/src/lib.rs", ""),
            ("avx2-dep/Cargo.toml", &dep("avx2-dep")),
            ("avx2-dep/src/lib.rs", ""),
            (
                "workspace/Cargo.toml",
                "[workspace]\nresolver = \"2\"\nmembers = [\"one\", \"two\", \"workspace-hack\"]\n",
            ),
            ("workspace/one/Cargo.toml", &member("one", "[]")),
            ("workspace/one/src/lib.rs", ""),
            ("workspace/two/Cargo.toml", &member("two", r#"["extra"]"#)),
            ("workspace/two/src/lib.rs", ""),
            ("workspace/workspace-hack/Cargo.toml", WORKSPACE_HACK),
            ("workspace/workspace-hack/src/lib.rs", ""),
            ("workspace/.config/hakari.toml", &hakari_toml),
        ]);
        Self { dir }
    }

    fn root(&self) -> Utf8PathBuf {
        self.dir.path().join("workspace")
    }

    #[track_caller]
    fn generate_and_verify(&self) {
        for command in ["generate", "verify"] {
            cargo_hakari(&self.root()).arg(command).assert().code(0);
        }
    }

    fn hakari_section(&self) -> String {
        let contents = fs::read_to_string(self.root().join("workspace-hack/Cargo.toml"))
            .expect("read workspace-hack manifest");
        let start = contents
            .find("### BEGIN HAKARI SECTION")
            .expect("section begins");
        contents[start..].to_owned()
    }
}
