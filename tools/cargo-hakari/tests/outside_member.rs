// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use snapbox::cmd::{Command, cargo_bin};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::TempDir;

const HAKARI_TOML: &str = "\
hakari-package = \"workspace-hack\"
resolver = \"2\"
dep-format-version = \"4\"
";

fn write_file(path: &Path, contents: &str) {
    let parent = path.parent().expect("file path has a parent");
    fs::create_dir_all(parent).expect("created parent dir");
    fs::write(path, contents).expect("wrote file");
}

fn write_workspace(root: &Path, members: &[&str]) -> PathBuf {
    let workspace_root = root.join("root");
    let members_toml: String = members
        .iter()
        .map(|member| format!("    \"{member}\",\n"))
        .collect();
    write_file(
        &workspace_root.join("Cargo.toml"),
        &format!("[workspace]\nresolver = \"2\"\nmembers = [\n{members_toml}]\n"),
    );
    write_file(&workspace_root.join(".config/hakari.toml"), HAKARI_TOML);
    workspace_root
}

fn write_crate(root: &Path, dir: &str, name: &str, workspace: Option<&str>) {
    let crate_dir = root.join(dir);
    let workspace_line = match workspace {
        Some(path) => format!("workspace = \"{path}\"\n"),
        None => String::new(),
    };
    let manifest = format!(
        "[package]\nname = \"{name}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n{workspace_line}"
    );
    write_file(&crate_dir.join("Cargo.toml"), &manifest);
    write_file(&crate_dir.join("src/lib.rs"), "");
}

#[track_caller]
fn run_manage_deps(workspace_root: &Path, flag: &str) {
    Command::new(cargo_bin!("cargo-hakari"))
        .args(["hakari", "manage-deps", flag])
        .current_dir(workspace_root)
        .env("CARGO_NET_OFFLINE", "true")
        .assert()
        .code(0);
}

#[track_caller]
fn assert_dep_path(root: &Path, dir: &str, expected_path: &str) {
    let manifest_path = root.join(dir).join("Cargo.toml");
    let contents = fs::read_to_string(&manifest_path).expect("read member manifest");
    let expected = format!("workspace-hack = {{ version = \"0.1\", path = \"{expected_path}\" }}");
    assert!(
        contents.contains(&expected),
        "expected {} to contain {expected:?}, got:\n{contents}",
        manifest_path.display(),
    );
}

#[cfg(unix)]
#[track_caller]
fn make_symlink(root: &Path, target: &str, link: &str) {
    std::os::unix::fs::symlink(root.join(target), root.join(link)).expect("created symlink");
}

#[test]
fn manage_deps_outside_workspace_root() {
    let base_dir = TempDir::new().expect("created temp dir");
    let root = base_dir.path();
    let workspace_root = write_workspace(
        root,
        &[
            "inside",
            "../outside",
            "../packages/app/nested",
            "workspace-hack",
        ],
    );
    write_crate(root, "root/workspace-hack", "workspace-hack", None);
    write_crate(root, "root/inside", "inside", None);
    write_crate(root, "outside", "outside", Some("../root"));
    write_crate(root, "packages/app/nested", "nested", Some("../../../root"));

    run_manage_deps(&workspace_root, "--yes");

    assert_dep_path(root, "root/inside", "../workspace-hack");
    assert_dep_path(root, "outside", "../root/workspace-hack");
    assert_dep_path(root, "packages/app/nested", "../../../root/workspace-hack");
    run_manage_deps(&workspace_root, "--dry-run");
}

#[test]
fn manage_deps_parent_of_workspace_root() {
    let base_dir = TempDir::new().expect("created temp dir");
    let root = base_dir.path();
    let workspace_root = write_workspace(root, &["..", "inside", "workspace-hack"]);
    write_crate(root, "", "parent-pkg", Some("root"));
    write_crate(root, "root/workspace-hack", "workspace-hack", None);
    write_crate(root, "root/inside", "inside", None);

    run_manage_deps(&workspace_root, "--yes");

    assert_dep_path(root, "", "root/workspace-hack");
    assert_dep_path(root, "root/inside", "../workspace-hack");
    run_manage_deps(&workspace_root, "--dry-run");
}

#[test]
fn manage_deps_workspace_hack_outside_root() {
    let base_dir = TempDir::new().expect("created temp dir");
    let root = base_dir.path();
    let workspace_root = write_workspace(
        root,
        &["inside", "../packages/app", "../shared/workspace-hack"],
    );
    write_crate(
        root,
        "shared/workspace-hack",
        "workspace-hack",
        Some("../../root"),
    );
    write_crate(root, "root/inside", "inside", None);
    write_crate(root, "packages/app", "app", Some("../../root"));

    run_manage_deps(&workspace_root, "--yes");

    assert_dep_path(root, "root/inside", "../../shared/workspace-hack");
    assert_dep_path(root, "packages/app", "../../shared/workspace-hack");
    run_manage_deps(&workspace_root, "--dry-run");
}

#[cfg(unix)]
#[test]
fn manage_deps_symlinked_members() {
    let base_dir = TempDir::new().expect("created temp dir");
    let root = base_dir.path();
    let workspace_root = write_workspace(
        root,
        &[
            "linked-in",
            "linked-nested",
            "../linked-out",
            "workspace-hack",
        ],
    );
    write_crate(root, "root/workspace-hack", "workspace-hack", None);
    write_crate(root, "elsewhere/a/b/c/linked-in", "linked-in", None);
    write_crate(root, "root/real/nested/pkg", "linked-nested", None);
    write_crate(
        root,
        "elsewhere/a/b/c/linked-out",
        "linked-out",
        Some("../root"),
    );

    make_symlink(root, "elsewhere/a/b/c/linked-in", "root/linked-in");
    make_symlink(root, "root/real/nested/pkg", "root/linked-nested");
    make_symlink(root, "elsewhere/a/b/c/linked-out", "linked-out");

    run_manage_deps(&workspace_root, "--yes");

    assert_dep_path(root, "root/linked-in", "../workspace-hack");
    assert_dep_path(root, "root/linked-nested", "../workspace-hack");
    assert_dep_path(root, "linked-out", "../root/workspace-hack");
    run_manage_deps(&workspace_root, "--dry-run");
}

#[cfg(unix)]
#[test]
fn manage_deps_symlinked_workspace_hack() {
    for target_relative_path in ["root/real-nested/wh", "elsewhere/wh"] {
        let base_dir = TempDir::new().expect("created temp dir");
        let root = base_dir.path();
        let workspace_root = write_workspace(root, &["crates/foo", "workspace-hack"]);
        write_crate(root, target_relative_path, "workspace-hack", None);
        write_crate(root, "root/crates/foo", "foo", None);

        make_symlink(root, target_relative_path, "root/workspace-hack");

        run_manage_deps(&workspace_root, "--yes");

        assert_dep_path(root, "root/crates/foo", "../../workspace-hack");
        run_manage_deps(&workspace_root, "--dry-run");
    }
}
