// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use crate::helpers::{cargo_hakari, temp_workspace};
use camino::Utf8Path;
use camino_tempfile::Utf8TempDir;
use std::fs;

const HAKARI_TOML: &str = "\
hakari-package = \"workspace-hack\"
resolver = \"2\"
dep-format-version = \"4\"
";

fn workspace_with_crates(
    workspace_dir: &str,
    members: &[&str],
    workspace_extra: &str,
    crates: &[(&str, &str, &str)],
) -> Utf8TempDir {
    let members_toml: String = members
        .iter()
        .map(|member| format!("    \"{member}\",\n"))
        .collect();
    let mut files = vec![
        (
            format!("{workspace_dir}/Cargo.toml"),
            format!(
                "[workspace]\nresolver = \"2\"\nmembers = [\n{members_toml}]\n{workspace_extra}\n"
            ),
        ),
        (
            format!("{workspace_dir}/.config/hakari.toml"),
            HAKARI_TOML.to_owned(),
        ),
    ];
    for (dir, name, extra) in crates {
        let manifest = format!(
            "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{extra}\n"
        );
        let prefix = if dir.is_empty() {
            String::new()
        } else {
            format!("{dir}/")
        };
        files.push((format!("{prefix}Cargo.toml"), manifest));
        files.push((format!("{prefix}src/lib.rs"), String::new()));
    }
    let refs: Vec<(&str, &str)> = files
        .iter()
        .map(|(path, contents)| (path.as_str(), contents.as_str()))
        .collect();
    temp_workspace(&refs)
}

fn workspace_with_outside_hack(workspace_dir: &str, workspace_ref: &str) -> Utf8TempDir {
    let pathdep_dir = format!("{workspace_dir}/pathdep");
    let inside_dir = format!("{workspace_dir}/inside");
    let app_extra = format!(
        "workspace = \"../../{workspace_ref}\"\n\n[dependencies]\n\
         pathdep = {{ path = \"../../{workspace_ref}/pathdep\", features = [\"feat-b\"] }}"
    );
    let hack_extra = format!(
        "workspace = \"../../{workspace_ref}\"\n\n\
         ### BEGIN HAKARI SECTION\n### END HAKARI SECTION"
    );
    workspace_with_crates(
        workspace_dir,
        &["inside", "../packages/app", "../shared/workspace-hack"],
        r#"exclude = ["pathdep"]"#,
        &[
            (
                &pathdep_dir,
                "pathdep",
                "\n[features]\nfeat-a = []\nfeat-b = []",
            ),
            (
                &inside_dir,
                "inside",
                concat!(
                    "\n[dependencies]\n",
                    r#"pathdep = { path = "../pathdep", features = ["feat-a"] }"#,
                ),
            ),
            ("packages/app", "app", &app_extra),
            ("shared/workspace-hack", "workspace-hack", &hack_extra),
        ],
    )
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
    let base_dir = workspace_with_crates(
        "root",
        &[
            "inside",
            "../outside",
            "../packages/app/nested",
            "workspace-hack",
        ],
        "",
        &[
            ("root/workspace-hack", "workspace-hack", ""),
            ("root/inside", "inside", ""),
            ("outside", "outside", r#"workspace = "../root""#),
            (
                "packages/app/nested",
                "nested",
                r#"workspace = "../../../root""#,
            ),
        ],
    );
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
    let base_dir = workspace_with_crates(
        "root",
        &["..", "inside", "workspace-hack"],
        "",
        &[
            ("", "parent-pkg", r#"workspace = "root""#),
            ("root/workspace-hack", "workspace-hack", ""),
            ("root/inside", "inside", ""),
        ],
    );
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

#[cfg(unix)]
#[test]
fn manage_deps_symlinked_members() {
    let base_dir = workspace_with_crates(
        "root",
        &[
            "linked-in",
            "linked-nested",
            "../linked-out",
            "workspace-hack",
        ],
        "",
        &[
            ("root/workspace-hack", "workspace-hack", ""),
            ("elsewhere/a/b/c/linked-in", "linked-in", ""),
            ("root/real/nested/pkg", "linked-nested", ""),
            (
                "elsewhere/a/b/c/linked-out",
                "linked-out",
                r#"workspace = "../root""#,
            ),
        ],
    );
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
        let base_dir = workspace_with_crates(
            "root",
            &["crates/foo", "workspace-hack"],
            "",
            &[
                (target_relative_path, "workspace-hack", ""),
                ("root/crates/foo", "foo", ""),
            ],
        );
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
