// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use crate::helpers::{cargo_hakari, temp_workspace};
use snapbox::str;
use std::os::unix::fs::symlink;

// Both packages have `publish = false`, so Cargo refuses to publish them and
// names the package it found. This shows which directory Cargo ran in, without
// using the network.
#[test]
fn publish_member_outside_symlinked_root() {
    let dir = temp_workspace(&[
        (
            "real/root/Cargo.toml",
            r#"
[workspace]
resolver = "2"
members = ["../packages/app", "workspace-hack"]
"#,
        ),
        (
            "real/root/.config/hakari.toml",
            r#"
hakari-package = "workspace-hack"
resolver = "2"
dep-format-version = "4"
"#,
        ),
        (
            "real/root/workspace-hack/Cargo.toml",
            r#"
[package]
name = "workspace-hack"
version = "0.1.0"
edition = "2021"
"#,
        ),
        ("real/root/workspace-hack/src/lib.rs", ""),
        (
            "packages/app/Cargo.toml",
            r#"
[package]
name = "app"
version = "0.1.0"
edition = "2021"
publish = false
workspace = "../../root-link"
"#,
        ),
        ("packages/app/src/lib.rs", ""),
        // `root-link/../packages/app` leads here, because the OS follows
        // `root-link` before it applies `..`.
        (
            "real/packages/app/Cargo.toml",
            r#"
[package]
name = "unrelated"
version = "0.1.0"
edition = "2021"
publish = false

[workspace]
"#,
        ),
        ("real/packages/app/src/lib.rs", ""),
    ]);
    symlink(dir.path().join("real/root"), dir.path().join("root-link")).expect("created symlink");

    cargo_hakari(&dir.path().join("packages/app"))
        .args(["publish", "-p", "app", "--dry-run"])
        .assert()
        .code(1)
        .stderr_eq(str![[r#"
...
error: `app` cannot be published.
...
"#]]);
}
