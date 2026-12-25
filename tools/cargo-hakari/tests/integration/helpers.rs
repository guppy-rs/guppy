// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use camino::Utf8Path;
use camino_tempfile::Utf8TempDir;
use snapbox::{
    Assert, Redactions,
    assert::DEFAULT_ACTION_ENV,
    cmd::{Command, cargo_bin},
};
use std::fs;

/// The list of environment variables read by env_logger and supports-color.
///
/// `RUST_LOG` is not used for fatal errors, but it is used for info.
const OUTPUT_ENV_VARS: [&str; 7] = [
    "RUST_LOG",
    "RUST_LOG_STYLE",
    "NO_COLOR",
    "CLICOLOR",
    "CLICOLOR_FORCE",
    "FORCE_COLOR",
    "IGNORE_IS_TERMINAL",
];

pub(crate) fn temp_workspace(files: &[(&str, &str)]) -> Utf8TempDir {
    let workspace = Utf8TempDir::new().expect("created temp dir");
    for (path, contents) in files {
        let path = workspace.path().join(path);
        let parent = path.parent().expect("file path has a parent");
        fs::create_dir_all(parent).expect("created parent dir");
        fs::write(&path, contents).expect("wrote file");
    }
    workspace
}

pub(crate) fn cargo_hakari(current_dir: &Utf8Path) -> Command {
    let mut command = Command::new(cargo_bin!("cargo-hakari"))
        .arg("hakari")
        .current_dir(current_dir)
        .env("CARGO_NET_OFFLINE", "true");
    for var in OUTPUT_ENV_VARS {
        command = command.env_remove(var);
    }
    command
}

pub(crate) fn redact_workspace(workspace: &Utf8Path) -> Assert {
    let canonical = workspace
        .canonicalize_utf8()
        .expect("workspace path is canonicalized");
    let mut redactions = Redactions::new();
    for path in [workspace.to_owned(), canonical] {
        // On Windows, a file URL has a slash before the drive letter, as in
        // `file:///C:/workspace`. Redact that slash too, so that the snapshots
        // are the same as on Unix. (Longer values are redacted first.)
        if cfg!(windows) {
            redactions
                .insert(
                    "[WORKSPACE]",
                    format!("/{}", path.as_str().replace('\\', "/")),
                )
                .expect("[WORKSPACE] is a valid placeholder");
        }
        redactions
            .insert("[WORKSPACE]", path.into_std_path_buf())
            .expect("[WORKSPACE] is a valid placeholder");
    }
    Assert::new()
        .action_env(DEFAULT_ACTION_ENV)
        .redact_with(redactions)
}
