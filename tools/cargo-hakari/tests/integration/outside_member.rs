// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use crate::helpers::{cargo_hakari, temp_workspace};
use camino::Utf8Path;
use camino_tempfile::Utf8TempDir;
use snapbox::str;
use std::fs;

const HAKARI_TOML: &str = r#"
hakari-package = "workspace-hack"
resolver = "2"
dep-format-version = "4"
"#;

const WORKSPACE_HACK_TOML: &str = r#"
[package]
name = "workspace-hack"
version = "0.1.0"
edition = "2021"
"#;

const INSIDE_TOML: &str = r#"
[package]
name = "inside"
version = "0.1.0"
edition = "2021"
"#;

// `root_dir` is the directory that contains the workspace, and `root_ref` is
// the path that members outside the root use to refer to it. They are different
// if the root is reached through a symlink.
fn workspace_with_outside_hack(root_dir: &str, root_ref: &str) -> Utf8TempDir {
    let app_toml = format!(
        r#"
[package]
name = "app"
version = "0.1.0"
edition = "2021"
workspace = "../../{root_ref}"

[dependencies]
pathdep = {{ path = "../../{root_ref}/pathdep", features = ["feat-b"] }}
"#
    );
    let workspace_hack_toml = format!(
        r#"
[package]
name = "workspace-hack"
version = "0.1.0"
edition = "2021"
workspace = "../../{root_ref}"

### BEGIN HAKARI SECTION
### END HAKARI SECTION
"#
    );
    temp_workspace(&[
        (
            &format!("{root_dir}/Cargo.toml"),
            r#"
[workspace]
resolver = "2"
members = ["inside", "../packages/app", "../shared/workspace-hack"]
exclude = ["pathdep"]
"#,
        ),
        (&format!("{root_dir}/.config/hakari.toml"), HAKARI_TOML),
        (
            &format!("{root_dir}/pathdep/Cargo.toml"),
            r#"
[package]
name = "pathdep"
version = "0.1.0"
edition = "2021"

[features]
feat-a = []
feat-b = []
"#,
        ),
        (&format!("{root_dir}/pathdep/src/lib.rs"), ""),
        (
            &format!("{root_dir}/inside/Cargo.toml"),
            r#"
[package]
name = "inside"
version = "0.1.0"
edition = "2021"

[dependencies]
pathdep = { path = "../pathdep", features = ["feat-a"] }
"#,
        ),
        (&format!("{root_dir}/inside/src/lib.rs"), ""),
        ("packages/app/Cargo.toml", &app_toml),
        ("packages/app/src/lib.rs", ""),
        ("shared/workspace-hack/Cargo.toml", &workspace_hack_toml),
        ("shared/workspace-hack/src/lib.rs", ""),
    ])
}

#[track_caller]
fn assert_manifest_contains(root: &Utf8Path, dir: &str, expected: &str) {
    let manifest_path = root.join(dir).join("Cargo.toml");
    let contents = fs::read_to_string(&manifest_path).expect("read manifest");
    assert!(
        contents.contains(expected),
        "expected {manifest_path} to contain {expected:?}, got:\n{contents}",
    );
}

#[track_caller]
fn assert_dep_path(root: &Utf8Path, dir: &str, expected_path: &str) {
    let expected = format!("workspace-hack = {{ version = \"0.1\", path = \"{expected_path}\" }}");
    assert_manifest_contains(root, dir, &expected);
}

#[cfg(unix)]
#[track_caller]
fn make_symlink(root: &Utf8Path, target: &str, link: &str) {
    std::os::unix::fs::symlink(root.join(target), root.join(link)).expect("created symlink");
}

#[test]
fn manage_deps_outside_workspace_root() {
    let base_dir = temp_workspace(&[
        (
            "root/Cargo.toml",
            r#"
[workspace]
resolver = "2"
members = [
    "inside",
    "../outside",
    "../packages/app/nested",
    "workspace-hack",
]
"#,
        ),
        ("root/.config/hakari.toml", HAKARI_TOML),
        ("root/workspace-hack/Cargo.toml", WORKSPACE_HACK_TOML),
        ("root/workspace-hack/src/lib.rs", ""),
        ("root/inside/Cargo.toml", INSIDE_TOML),
        ("root/inside/src/lib.rs", ""),
        (
            "outside/Cargo.toml",
            r#"
[package]
name = "outside"
version = "0.1.0"
edition = "2021"
workspace = "../root"
"#,
        ),
        ("outside/src/lib.rs", ""),
        (
            "packages/app/nested/Cargo.toml",
            r#"
[package]
name = "nested"
version = "0.1.0"
edition = "2021"
workspace = "../../../root"
"#,
        ),
        ("packages/app/nested/src/lib.rs", ""),
    ]);
    let root = base_dir.path();
    let workspace_root = root.join("root");

    cargo_hakari(&workspace_root)
        .args(["manage-deps", "--yes"])
        .assert()
        .code(0);

    assert_dep_path(root, "root/inside", "../workspace-hack");
    assert_dep_path(root, "outside", "../root/workspace-hack");
    assert_dep_path(root, "packages/app/nested", "../../../root/workspace-hack");

    cargo_hakari(&workspace_root)
        .args(["manage-deps", "--dry-run"])
        .assert()
        .code(0);
}

#[test]
fn manage_deps_parent_of_workspace_root() {
    let base_dir = temp_workspace(&[
        (
            "root/Cargo.toml",
            r#"
[workspace]
resolver = "2"
members = [
    "..",
    "inside",
    "workspace-hack",
]
"#,
        ),
        ("root/.config/hakari.toml", HAKARI_TOML),
        (
            "Cargo.toml",
            r#"
[package]
name = "parent-pkg"
version = "0.1.0"
edition = "2021"
workspace = "root"
"#,
        ),
        ("src/lib.rs", ""),
        ("root/workspace-hack/Cargo.toml", WORKSPACE_HACK_TOML),
        ("root/workspace-hack/src/lib.rs", ""),
        ("root/inside/Cargo.toml", INSIDE_TOML),
        ("root/inside/src/lib.rs", ""),
    ]);
    let root = base_dir.path();
    let workspace_root = root.join("root");

    cargo_hakari(&workspace_root)
        .args(["manage-deps", "--yes"])
        .assert()
        .code(0);

    assert_dep_path(root, "", "root/workspace-hack");
    assert_dep_path(root, "root/inside", "../workspace-hack");

    cargo_hakari(&workspace_root)
        .args(["manage-deps", "--dry-run"])
        .assert()
        .code(0);
}

#[test]
fn outside_root_workspace_hack_generate_and_manage_deps() {
    let base_dir = workspace_with_outside_hack("root", "root");
    let root = base_dir.path();
    let workspace_root = root.join("root");

    cargo_hakari(&workspace_root)
        .arg("generate")
        .assert()
        .code(0);

    assert_manifest_contains(
        root,
        "shared/workspace-hack",
        r#"pathdep = { path = "../../root/pathdep", default-features = false, features = ["feat-a", "feat-b"] }"#,
    );

    cargo_hakari(&workspace_root)
        .args(["generate", "--diff"])
        .assert()
        .code(0);

    cargo_hakari(&workspace_root)
        .args(["manage-deps", "--yes"])
        .assert()
        .code(0);

    assert_dep_path(root, "root/inside", "../../shared/workspace-hack");
    assert_dep_path(root, "packages/app", "../../shared/workspace-hack");

    cargo_hakari(&workspace_root)
        .args(["manage-deps", "--dry-run"])
        .assert()
        .code(0);
}

// `app` has `publish = false`, so `cargo publish` always fails without using
// the network, and hakari restores the dependency that it removed.
#[test]
fn publish_restores_dependency_outside_workspace_root() {
    const APP_TOML: &str = r#"
[package]
name = "app"
version = "0.1.0"
edition = "2021"
publish = false
workspace = "../../root"

[dependencies]
workspace-hack = { version = "0.1", path = "../../root/workspace-hack" }
"#;
    let base_dir = temp_workspace(&[
        (
            "root/Cargo.toml",
            r#"
[workspace]
resolver = "2"
members = ["../packages/app", "workspace-hack"]
"#,
        ),
        ("root/.config/hakari.toml", HAKARI_TOML),
        (
            "root/workspace-hack/Cargo.toml",
            r#"
[package]
name = "workspace-hack"
version = "0.1.0"
edition = "2021"
publish = false
"#,
        ),
        ("root/workspace-hack/src/lib.rs", ""),
        ("packages/app/Cargo.toml", APP_TOML),
        ("packages/app/src/lib.rs", ""),
    ]);
    let root = base_dir.path();

    cargo_hakari(&root.join("root"))
        .args(["publish", "-p", "app", "--dry-run"])
        .assert()
        .code(1)
        .stderr_eq(str![[r#"
info: removing dependency from app to workspace-hack
...
error: `app` cannot be published.
...
"#]]);

    let contents = fs::read_to_string(root.join("packages/app/Cargo.toml")).expect("read manifest");
    assert_eq!(contents, APP_TOML, "the dependency is restored");
}

#[cfg(unix)]
#[test]
fn manage_deps_symlinked_members() {
    let base_dir = temp_workspace(&[
        (
            "root/Cargo.toml",
            r#"
[workspace]
resolver = "2"
members = [
    "linked-in",
    "linked-nested",
    "../linked-out",
    "workspace-hack",
]
"#,
        ),
        ("root/.config/hakari.toml", HAKARI_TOML),
        ("root/workspace-hack/Cargo.toml", WORKSPACE_HACK_TOML),
        ("root/workspace-hack/src/lib.rs", ""),
        (
            "elsewhere/a/b/c/linked-in/Cargo.toml",
            r#"
[package]
name = "linked-in"
version = "0.1.0"
edition = "2021"
"#,
        ),
        ("elsewhere/a/b/c/linked-in/src/lib.rs", ""),
        (
            "root/real/nested/pkg/Cargo.toml",
            r#"
[package]
name = "linked-nested"
version = "0.1.0"
edition = "2021"
"#,
        ),
        ("root/real/nested/pkg/src/lib.rs", ""),
        (
            "elsewhere/a/b/c/linked-out/Cargo.toml",
            r#"
[package]
name = "linked-out"
version = "0.1.0"
edition = "2021"
workspace = "../root"
"#,
        ),
        ("elsewhere/a/b/c/linked-out/src/lib.rs", ""),
    ]);
    let root = base_dir.path();
    let workspace_root = root.join("root");

    make_symlink(root, "elsewhere/a/b/c/linked-in", "root/linked-in");
    make_symlink(root, "root/real/nested/pkg", "root/linked-nested");
    make_symlink(root, "elsewhere/a/b/c/linked-out", "linked-out");

    cargo_hakari(&workspace_root)
        .args(["manage-deps", "--yes"])
        .assert()
        .code(0);

    assert_dep_path(root, "root/linked-in", "../workspace-hack");
    assert_dep_path(root, "root/linked-nested", "../workspace-hack");
    assert_dep_path(root, "linked-out", "../root/workspace-hack");

    cargo_hakari(&workspace_root)
        .args(["manage-deps", "--dry-run"])
        .assert()
        .code(0);
}

#[cfg(unix)]
#[test]
fn manage_deps_symlinked_workspace_hack() {
    for target_relative_path in ["root/real-nested/wh", "elsewhere/wh"] {
        let base_dir = temp_workspace(&[
            (
                "root/Cargo.toml",
                r#"
[workspace]
resolver = "2"
members = [
    "crates/foo",
    "workspace-hack",
]
"#,
            ),
            ("root/.config/hakari.toml", HAKARI_TOML),
            (
                &format!("{target_relative_path}/Cargo.toml"),
                WORKSPACE_HACK_TOML,
            ),
            (&format!("{target_relative_path}/src/lib.rs"), ""),
            (
                "root/crates/foo/Cargo.toml",
                r#"
[package]
name = "foo"
version = "0.1.0"
edition = "2021"
"#,
            ),
            ("root/crates/foo/src/lib.rs", ""),
        ]);
        let root = base_dir.path();
        let workspace_root = root.join("root");

        make_symlink(root, target_relative_path, "root/workspace-hack");

        cargo_hakari(&workspace_root)
            .args(["manage-deps", "--yes"])
            .assert()
            .code(0);

        assert_dep_path(root, "root/crates/foo", "../../workspace-hack");

        cargo_hakari(&workspace_root)
            .args(["manage-deps", "--dry-run"])
            .assert()
            .code(0);
    }
}

#[cfg(unix)]
#[test]
fn generate_with_symlinked_root_and_outside_workspace_hack() {
    let base_dir = workspace_with_outside_hack("real/root", "root-link");
    let root = base_dir.path();
    make_symlink(root, "real/root", "root-link");
    // Run from `packages/app` so Cargo follows `workspace = "../../root-link"`
    // and reports `root-link` as `workspace_root` instead of resolving the
    // symlink via `getcwd`.
    let member_dir = root.join("packages/app");

    cargo_hakari(&member_dir).arg("generate").assert().code(0);

    assert_manifest_contains(
        root,
        "shared/workspace-hack",
        r#"pathdep = { path = "../../root-link/pathdep", default-features = false, features = ["feat-a", "feat-b"] }"#,
    );

    cargo_hakari(&member_dir)
        .args(["generate", "--diff"])
        .assert()
        .code(0);
}
