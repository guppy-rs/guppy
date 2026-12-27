// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Facilities for writing out TOML data from a Hakari map.

#[cfg(feature = "cli-support")]
use crate::summaries::HakariBuilderSummary;
use crate::{
    DepFormatVersion,
    hakari::{HakariBuilder, OutputDependency, OutputMap},
    helpers::{VersionDisplay, relative_dep_path},
    platforms::OutputPlatform,
};
use ahash::AHashMap;
use camino::{Utf8Component, Utf8Path, Utf8PathBuf, Utf8Prefix};
use cfg_if::cfg_if;
use guppy::{
    PackageId,
    graph::{ExternalSource, GitReq, PackageMetadata, PackageSource, cargo::BuildPlatform},
};
use iddqd::{IdOrdItem, IdOrdMap, id_upcast};
use std::{
    borrow::Cow,
    collections::HashSet,
    error, fmt,
    hash::{Hash, Hasher},
};
use toml_edit::{Array, DocumentMut, InlineTable, Item, Table, Value};
use twox_hash::XxHash64;

/// Options for Hakari TOML output.
#[derive(Clone, Debug)]
pub struct HakariOutputOptions {
    pub(crate) exact_versions: bool,
    pub(crate) absolute_paths: bool,
    #[cfg(feature = "cli-support")]
    pub(crate) builder_summary: bool,
}

impl HakariOutputOptions {
    /// Creates a new instance with default settings.
    ///
    /// The default settings are:
    /// * do not output exact versions
    /// * do not output a summary of builder options
    pub fn new() -> Self {
        Self {
            exact_versions: false,
            absolute_paths: false,
            #[cfg(feature = "cli-support")]
            builder_summary: false,
        }
    }

    /// If set to true, outputs exact versions in package version fields.
    ///
    /// By default, Hakari outputs the loosest possible version requirement that matches the
    /// specified package. This is generally appropriate  if the `Cargo.lock` file isn't checked in,
    /// and there's no automated process keeping the dependencies up-to-date.
    ///
    /// In some cases one may wish to output the exact versions selected instead. For example:
    /// * The `Cargo.lock` file is checked in and all developers have matching lockfiles.
    /// * A tool like [Dependabot](https://dependabot.com/) is configured to update `Cargo.toml`
    ///   files to their latest versions.
    ///
    /// ## Note
    ///
    /// If set to true, and the `Cargo.lock` file isn't checked in, Hakari's output will vary based
    /// on the repository it is run in. Most of the time this isn't desirable.
    pub fn set_exact_versions(&mut self, exact_versions: bool) -> &mut Self {
        self.exact_versions = exact_versions;
        self
    }

    /// If set to true, outputs absolute paths for path dependencies.
    ///
    /// By default, `hakari` outputs relative paths, for example:
    ///
    /// ```toml
    /// path-dependency = { path = "../../path-dependency" }
    /// ```
    ///
    /// If set to true, `hakari` will output absolute paths, for example:
    ///
    /// ```toml
    /// path-dependency = { path = "/path/to/path-dependency" }
    /// ```
    ///
    /// In most situations, relative paths lead to better results. Use with care.
    ///
    /// ## Notes
    ///
    /// If set to false, a Hakari package must be specified in [`HakariBuilder`](HakariBuilder). If
    /// it isn't and Hakari needs to output a relative path,
    /// [`TomlOutError::PathWithoutHakari`](TomlOutError::PathWithoutHakari) will be returned.
    pub fn set_absolute_paths(&mut self, absolute_paths: bool) -> &mut Self {
        self.absolute_paths = absolute_paths;
        self
    }

    /// If set to true, outputs a summary of the builder options used to generate the `Hakari`, as
    /// TOML comments.
    ///
    /// The options are output as a header in the Hakari section:
    ///
    /// ```toml
    /// # resolver = "2"
    /// # platforms = [...]
    /// ...
    /// ```
    ///
    /// Requires the `cli-support` feature to be enabled.
    #[cfg(feature = "cli-support")]
    pub fn set_builder_summary(&mut self, builder_summary: bool) -> &mut Self {
        self.builder_summary = builder_summary;
        self
    }
}

impl Default for HakariOutputOptions {
    fn default() -> Self {
        Self::new()
    }
}

/// An error that occurred while writing out TOML.
#[derive(Debug)]
#[non_exhaustive]
pub enum TomlOutError {
    /// An error occurred while serializing TOML.
    ///
    /// This option is only present if the `cli-support` feature is enabled.
    #[cfg(feature = "cli-support")]
    Toml {
        /// A context string for the error.
        context: Cow<'static, str>,

        /// The underlying error.
        err: toml::ser::Error,
    },

    /// An error occurred while writing to a `fmt::Write` instance.
    FmtWrite(fmt::Error),

    /// Attempted to output a path dependency, but a Hakari package wasn't provided to the builder.
    ///
    /// If any path dependencies need to be unified, the location of the Hakari package must be
    /// specified so that a relative path can be displayed.
    PathWithoutHakari {
        /// The package ID that Hakari tried to write out a dependency line for.
        package_id: PackageId,

        /// The relative path to the package from the root of the workspace.
        rel_path: Utf8PathBuf,
    },

    /// An external source wasn't recognized by guppy.
    UnrecognizedExternal {
        /// The package ID that Hakari tried to write out a dependency line for.
        package_id: PackageId,

        /// The source string that wasn't recognized.
        source: String,
    },

    /// An external registry was found and wasn't passed into [`HakariOutputOptions`].
    UnrecognizedRegistry {
        /// The package ID that Hakari tried to write out a dependency line for.
        package_id: PackageId,

        /// The registry URL that wasn't recognized.
        registry_url: String,
    },
}

/// The name a dependency is written out under in the workspace-hack's
/// `Cargo.toml`.
#[derive(Clone, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
pub enum TomlName<'g> {
    /// The package name, used when the workspace-hack contains one version
    /// of the package.
    Plain(&'g str),

    /// The package name with a hash appended, used when the workspace-hack
    /// contains more than one version of the package.
    Hashed(Box<str>),
}

impl TomlName<'_> {
    /// Returns the name as a string.
    pub fn as_str(&self) -> &str {
        match self {
            Self::Plain(name) => name,
            Self::Hashed(name) => name,
        }
    }
}

impl fmt::Display for TomlName<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A dependency line in the workspace-hack's `Cargo.toml`, keyed by the name
/// it is written out under.
#[derive(Clone, Debug)]
pub struct TomlNameEntry<'g> {
    toml_name: TomlName<'g>,
    package: PackageMetadata<'g>,
}

impl<'g> TomlNameEntry<'g> {
    /// Returns the name this dependency is written out under.
    pub fn toml_name(&self) -> &TomlName<'g> {
        &self.toml_name
    }

    /// Returns the package this dependency line refers to.
    pub fn package(&self) -> &PackageMetadata<'g> {
        &self.package
    }
}

impl<'g> IdOrdItem for TomlNameEntry<'g> {
    type Key<'a>
        = &'a str
    where
        Self: 'a;

    fn key(&self) -> Self::Key<'_> {
        self.toml_name.as_str()
    }

    id_upcast!();
}

/// Returns a map from dependency names as present in the workspace `Cargo.toml` to their
/// corresponding package metadatas.
pub(crate) fn toml_name_map<'g>(
    output_map: &OutputMap<'g>,
    dep_format: DepFormatVersion,
) -> IdOrdMap<TomlNameEntry<'g>> {
    let mut packages_by_name: AHashMap<&'g str, AHashMap<_, _>> = AHashMap::new();
    for dependency in output_map {
        let package = &dependency.package;
        packages_by_name
            .entry(package.name())
            .or_default()
            .insert(package.id(), package);
    }

    // A hashed name colliding with another TOML name would already produce a
    // duplicate key in the written-out Cargo.toml, so treat it as an invariant
    // violation here rather than silently dropping a line. (We should consider
    // handling this better in the future.)
    let mut toml_name_map = IdOrdMap::new();
    for (name, packages) in packages_by_name {
        if packages.len() > 1 {
            // Make hashed names for each package.
            for (_, package) in packages {
                let hashed_name = make_hashed_name(package, dep_format);
                toml_name_map
                    .insert_unique(TomlNameEntry {
                        toml_name: TomlName::Hashed(hashed_name.into_boxed_str()),
                        package: *package,
                    })
                    .expect("hashed names are unique within the workspace-hack");
            }
        } else {
            toml_name_map
                .insert_unique(TomlNameEntry {
                    toml_name: TomlName::Plain(name),
                    package: *packages.into_values().next().expect("at least 1 element"),
                })
                .expect("package names are unique within the workspace-hack");
        }
    }

    toml_name_map
}

impl From<fmt::Error> for TomlOutError {
    fn from(err: fmt::Error) -> Self {
        TomlOutError::FmtWrite(err)
    }
}

impl fmt::Display for TomlOutError {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            #[cfg(feature = "cli-support")]
            TomlOutError::Toml { context, .. } => write!(f, "while serializing TOML: {context}"),
            TomlOutError::FmtWrite(_) => write!(f, "while writing to fmt::Write"),
            TomlOutError::PathWithoutHakari {
                package_id,
                rel_path,
            } => write!(
                f,
                "for path dependency '{package_id}', no Hakari package was specified (relative path {rel_path})",
            ),
            TomlOutError::UnrecognizedExternal { package_id, source } => write!(
                f,
                "for third-party dependency '{package_id}', unrecognized external source {source}",
            ),
            TomlOutError::UnrecognizedRegistry {
                package_id,
                registry_url,
            } => {
                write!(
                    f,
                    "for third-party dependency '{package_id}', unrecognized registry at URL {registry_url}",
                )
            }
        }
    }
}

impl error::Error for TomlOutError {
    fn source(&self) -> Option<&(dyn error::Error + 'static)> {
        match self {
            #[cfg(feature = "cli-support")]
            TomlOutError::Toml { err, .. } => Some(err),
            TomlOutError::FmtWrite(err) => Some(err),
            TomlOutError::PathWithoutHakari { .. }
            | TomlOutError::UnrecognizedExternal { .. }
            | TomlOutError::UnrecognizedRegistry { .. } => None,
        }
    }
}

pub(crate) fn write_toml(
    builder: &HakariBuilder<'_>,
    output_map: &OutputMap<'_>,
    options: &HakariOutputOptions,
    dep_format: DepFormatVersion,
    mut out: impl fmt::Write,
) -> Result<(), TomlOutError> {
    cfg_if! {
        if #[cfg(feature = "cli-support")] {
            if options.builder_summary {
                let summary = HakariBuilderSummary::new(builder);
                summary.write_comment(&mut out)?;
                writeln!(out)?;
            }
        }
    }

    let mut packages_by_name: AHashMap<&str, HashSet<_>> = AHashMap::new();
    for dependency in output_map {
        packages_by_name
            .entry(dependency.package.name())
            .or_default()
            .insert(dependency.package.id());
    }

    let hakari_manifest_path = builder
        .hakari_package()
        .map(|package| package.manifest_path());

    let mut document = DocumentMut::new();

    // Remove the leading newline from the first visual table to match what older versions of
    // hakari did.
    let mut first_element = true;

    for (key, section) in output_map.chunk_by_key(|dependency| dependency.output_key) {
        let dep_table_parent = match key.platform {
            OutputPlatform::Platform(idx) => {
                let target_table = get_or_insert_table(document.as_table_mut(), "target");
                let triple_str = builder
                    .platforms
                    .output_triple(idx)
                    .expect("output map's platforms are from this builder");
                get_or_insert_table(target_table, triple_str)
            }
            OutputPlatform::Always => document.as_table_mut(),
        };

        let dep_table = match key.build_platform {
            BuildPlatform::Target => get_or_insert_table(dep_table_parent, "dependencies"),
            BuildPlatform::Host => get_or_insert_table(dep_table_parent, "build-dependencies"),
        };

        if first_element {
            dep_table.decor_mut().set_prefix("");
            first_element = false;
        }

        for OutputDependency {
            output_key: _,
            package: dep,
            features: all_features,
        } in section
        {
            let mut itable = InlineTable::new();

            let name: Cow<str> = if packages_by_name[dep.name()].len() > 1 {
                itable.insert("package", dep.name().into());
                make_hashed_name(dep, dep_format).into()
            } else {
                dep.name().into()
            };

            let source = dep.source();
            if source.is_crates_io() {
                itable.insert(
                    "version",
                    format!(
                        "{}",
                        VersionDisplay::new(
                            dep.version(),
                            options.exact_versions,
                            dep_format < DepFormatVersion::V3
                        )
                    )
                    .into(),
                );
            } else {
                match source {
                    PackageSource::Workspace(path) | PackageSource::Path(path) => {
                        // PackageSource::Workspace shouldn't be possible unless the Hakari map
                        // was fiddled with. Regardless, we can handle it fine.
                        let path_out = if options.absolute_paths {
                            dep.manifest_path()
                                .parent()
                                .expect("manifest path has a parent")
                                .to_owned()
                        } else {
                            let hakari_manifest_path = hakari_manifest_path.ok_or_else(|| {
                                TomlOutError::PathWithoutHakari {
                                    package_id: dep.id().clone(),
                                    rel_path: path.to_path_buf(),
                                }
                            })?;
                            relative_dep_path(dep.manifest_path(), hakari_manifest_path)
                        }
                        .into_string();

                        cfg_if! {
                            if #[cfg(windows)] {
                                // TODO: is replacing \\ with / totally safe on Windows? Might run
                                // into issues with UNC paths.
                                let path_out = path_out.replace("\\", "/");
                                itable.insert("path", path_out.into());
                            } else {
                                itable.insert("path", path_out.into());
                            }
                        };
                    }
                    PackageSource::External(s) => match source.parse_external() {
                        Some(ExternalSource::Git {
                            repository, req, ..
                        }) => {
                            itable.insert("git", repository.into());
                            match req {
                                GitReq::Branch(branch) => {
                                    itable.insert("branch", branch.into());
                                }
                                GitReq::Tag(tag) => {
                                    itable.insert("tag", tag.into());
                                }
                                GitReq::Rev(rev) => {
                                    itable.insert("rev", rev.into());
                                }
                                GitReq::Default => {}
                                _ => {
                                    return Err(TomlOutError::UnrecognizedExternal {
                                        package_id: dep.id().clone(),
                                        source: s.to_string(),
                                    });
                                }
                            };
                        }
                        Some(ExternalSource::Registry(registry_url)) => {
                            let registry =
                                builder.registries.get2(registry_url).ok_or_else(|| {
                                    TomlOutError::UnrecognizedRegistry {
                                        package_id: dep.id().clone(),
                                        registry_url: registry_url.to_owned(),
                                    }
                                })?;
                            itable.insert(
                                "version",
                                format!(
                                    "{}",
                                    VersionDisplay::new(
                                        dep.version(),
                                        options.exact_versions,
                                        dep_format < DepFormatVersion::V3
                                    )
                                )
                                .into(),
                            );
                            itable.insert("registry", registry.name.clone().into());
                        }
                        Some(ExternalSource::Sparse(registry_url)) => {
                            let registry = builder
                                .registries
                                .get2(
                                    format!("{}{}", ExternalSource::SPARSE_PLUS, registry_url)
                                        .as_str(),
                                )
                                .ok_or_else(|| TomlOutError::UnrecognizedRegistry {
                                    package_id: dep.id().clone(),
                                    registry_url: registry_url.to_owned(),
                                })?;
                            itable.insert(
                                "version",
                                format!(
                                    "{}",
                                    VersionDisplay::new(
                                        dep.version(),
                                        options.exact_versions,
                                        dep_format < DepFormatVersion::V3
                                    )
                                )
                                .into(),
                            );
                            itable.insert("registry", registry.name.clone().into());
                        }
                        _ => {
                            return Err(TomlOutError::UnrecognizedExternal {
                                package_id: dep.id().clone(),
                                source: s.to_string(),
                            });
                        }
                    },
                }
            };

            if !all_features.contains(&"default") {
                itable.insert("default-features", false.into());
            }

            let feature_array: Array = all_features
                .iter()
                .filter_map(|&label| {
                    // Only care about named features here.
                    match label {
                        "default" => None,
                        feature_name => Some(feature_name),
                    }
                })
                .collect();
            if !feature_array.is_empty() {
                itable.insert("features", feature_array.into());
            }

            itable.fmt();

            dep_table.insert(name.as_ref(), Item::Value(Value::InlineTable(itable)));
        }

        if dep_format >= DepFormatVersion::V4 {
            dep_table.sort_values();
        }
    }

    // Match formatting with older versions of hakari: if the document is non-empty, print out a
    // newline at the end.
    write!(out, "{document}")?;
    if !document.is_empty() {
        writeln!(out)?;
    }

    Ok(())
}

/// Generate a unique, stable package name from the metadata.
fn make_hashed_name(dep: &PackageMetadata<'_>, dep_format: DepFormatVersion) -> String {
    // Use a fixed seed to ensure stable hashes.
    let mut hasher = XxHash64::default();
    // Use the minimal version so that a bump from e.g. 0.2.5 to 0.2.6 doesn't change the hash.
    let minimal_version = format!(
        "{}",
        // We use a slightly different hashing scheme for V3+ formats (this is more correct but we
        // don't want to change hashes for folks on older versions.).
        VersionDisplay::new(dep.version(), false, dep_format < DepFormatVersion::V3)
    );
    minimal_version.hash(&mut hasher);
    hash_package_source(dep.source(), &mut hasher);
    let hash = hasher.finish();

    format!("{}-{:x}", dep.name(), hash)
}

// Hash algorithm for `PackageSource`.
//
// This matches what `derive(Hash)` on `PackageSource` produced with camino
// 1.2.1. That was always a bit of an abuse of the `Hash` impl, since its exact
// result for a type isn't part of the public API. Well, that's coming back to
// bite us now, since camino 1.2.3 changed `Utf8Path`'s `Hash` impl.
fn hash_package_source<H: Hasher>(source: PackageSource<'_>, hasher: &mut H) {
    match source {
        PackageSource::Workspace(path) => {
            hash_discriminant(0, hasher);
            hash_utf8_path(path, hasher);
        }
        PackageSource::Path(path) => {
            hash_discriminant(1, hasher);
            hash_utf8_path(path, hasher);
        }
        PackageSource::External(source) => {
            hash_discriminant(2, hasher);
            hash_str(source, hasher);
        }
    }
}

fn hash_utf8_path<H: Hasher>(path: &Utf8Path, hasher: &mut H) {
    for component in path.components() {
        match component {
            Utf8Component::Prefix(prefix) => {
                hash_discriminant(0, hasher);
                hash_utf8_prefix(prefix.kind(), hasher);
            }
            Utf8Component::RootDir => hash_discriminant(1, hasher),
            Utf8Component::CurDir => hash_discriminant(2, hasher),
            Utf8Component::ParentDir => hash_discriminant(3, hasher),
            Utf8Component::Normal(name) => {
                hash_discriminant(4, hasher);
                hash_str(name, hasher);
            }
        }
    }
}

fn hash_utf8_prefix<H: Hasher>(prefix: Utf8Prefix<'_>, hasher: &mut H) {
    match prefix {
        Utf8Prefix::Verbatim(name) => {
            hash_discriminant(0, hasher);
            hash_os_str(name, hasher);
        }
        Utf8Prefix::VerbatimUNC(server, share) => {
            hash_discriminant(1, hasher);
            hash_os_str(server, hasher);
            hash_os_str(share, hasher);
        }
        Utf8Prefix::VerbatimDisk(drive) => {
            hash_discriminant(2, hasher);
            hasher.write_u8(drive);
        }
        Utf8Prefix::DeviceNS(device) => {
            hash_discriminant(3, hasher);
            hash_os_str(device, hasher);
        }
        Utf8Prefix::UNC(server, share) => {
            hash_discriminant(4, hasher);
            hash_os_str(server, hasher);
            hash_os_str(share, hasher);
        }
        Utf8Prefix::Disk(drive) => {
            hash_discriminant(5, hasher);
            hasher.write_u8(drive);
        }
    }
}

fn hash_discriminant<H: Hasher>(discriminant: isize, hasher: &mut H) {
    hasher.write_isize(discriminant);
}

fn hash_str<H: Hasher>(s: &str, hasher: &mut H) {
    hasher.write(s.as_bytes());
    hasher.write_u8(0xff);
}

fn hash_os_str<H: Hasher>(s: &str, hasher: &mut H) {
    hasher.write_usize(s.len());
    hasher.write(s.as_bytes());
}

fn get_or_insert_table<'t>(parent: &'t mut Table, key: &str) -> &'t mut Table {
    let table = parent
        .entry(key)
        .or_insert(Item::Table(Table::new()))
        .as_table_mut()
        .expect("just inserted this table");
    table.set_implicit(true);
    table
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::helpers::TempWorkspace;
    use fixtures::json::*;
    use guppy::graph::DependencyDirection;
    use std::collections::{BTreeMap, btree_map::Entry};

    #[test]
    fn absolute_path_outside_workspace_root() {
        let workspace = TempWorkspace::new(
            &[("dep", "")],
            &[(
                "one",
                "[dependencies]\ndep = { path = \"../../third-party/dep\" }\n",
            )],
        );
        let graph = workspace.graph();
        let mut builder = HakariBuilder::new(&graph, None).expect("builder created");
        builder.set_output_single_feature(true);
        let mut options = HakariOutputOptions::new();
        options.set_absolute_paths(true);
        let toml = builder
            .compute()
            .to_toml_string(&options)
            .expect("TOML generated");

        let base_dir = graph
            .workspace()
            .root()
            .parent()
            .expect("workspace root has a parent");
        let expected = format!("path = \"{base_dir}/third-party/dep\"").replace('\\', "/");
        assert!(
            toml.contains(&expected),
            "expected {expected} in the output, got:\n{toml}"
        );
    }

    #[test]
    fn make_package_name_unique() {
        for (&name, fixture) in JsonFixture::all_fixtures() {
            let mut names_seen: BTreeMap<String, PackageMetadata<'_>> = BTreeMap::new();
            let graph = fixture.graph();
            for package in graph.resolve_all().packages(DependencyDirection::Forward) {
                match names_seen.entry(make_hashed_name(&package, DepFormatVersion::V3)) {
                    Entry::Vacant(entry) => {
                        entry.insert(package);
                    }
                    Entry::Occupied(entry) => {
                        panic!(
                            "for fixture '{}', duplicate generated package name '{}'. packages\n\
                        * {}\n\
                        * {}",
                            name,
                            entry.key(),
                            entry.get().id(),
                            package.id()
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn make_package_name_stable() {
        let graph = JsonFixture::metadata2().graph();

        let mut path_dep = None;
        let mut external_dep = None;
        for package in graph.resolve_all().packages(DependencyDirection::Forward) {
            if package.name() != "walkdir" {
                continue;
            }
            match package.source() {
                // Workspace members never appear in the hakari output.
                PackageSource::Workspace(_) => {}
                PackageSource::Path(_) => {
                    assert!(
                        path_dep.replace(package).is_none(),
                        "metadata2 has exactly one path walkdir"
                    );
                }
                PackageSource::External(_) => {
                    assert!(
                        external_dep.replace(package).is_none(),
                        "metadata2 has exactly one external walkdir"
                    );
                }
            }
        }

        let path_dep = path_dep.expect("metadata2 has a path walkdir");
        let external_dep = external_dep.expect("metadata2 has an external walkdir");

        static EXPECTED: &[(DepFormatVersion, &str, &str)] = &[
            (
                DepFormatVersion::V1,
                "walkdir-cd6c3afff8ff167c",
                "walkdir-f595c2ba2a3f28df",
            ),
            (
                DepFormatVersion::V2,
                "walkdir-cd6c3afff8ff167c",
                "walkdir-f595c2ba2a3f28df",
            ),
            (
                DepFormatVersion::V3,
                "walkdir-cd6c3afff8ff167c",
                "walkdir-f595c2ba2a3f28df",
            ),
            (
                DepFormatVersion::V4,
                "walkdir-cd6c3afff8ff167c",
                "walkdir-f595c2ba2a3f28df",
            ),
        ];

        for &(dep_format, expected_path, expected_external) in EXPECTED {
            assert_eq!(
                make_hashed_name(&path_dep, dep_format),
                expected_path,
                "path walkdir name is stable at dep format {dep_format}; a \
                 change here renames every workspace-hack entry for a path \
                 dependency"
            );
            assert_eq!(
                make_hashed_name(&external_dep, dep_format),
                expected_external,
                "external walkdir name is stable at dep format {dep_format}; \
                 a change here renames every workspace-hack entry"
            );
        }
    }

    #[test]
    fn alternate_registries() {
        let fixture = JsonFixture::metadata_alternate_registries();
        let mut builder =
            HakariBuilder::new(fixture.graph(), None).expect("builder initialization succeeded");
        builder.set_output_single_feature(true);
        let hakari = builder.compute();

        // Not plugging in the registry should generate an error.
        let output_options = HakariOutputOptions::new();
        hakari
            .to_toml_string(&output_options)
            .expect_err("no alternate registry specified => error");

        let mut builder =
            HakariBuilder::new(fixture.graph(), None).expect("builder initialization succeeded");
        builder.set_output_single_feature(true);
        builder.add_registries([("alt-registry", METADATA_ALTERNATE_REGISTRY_URL)]);
        let hakari = builder.compute();

        let output = hakari
            .to_toml_string(&output_options)
            .expect("alternate registry specified => success");

        static MATCH_STRINGS: &[&str] = &[
            // Two copies of serde, one from the main registry and one from the alt
            r#"serde-e7e45184a9cd0878 = { package = "serde", version = "1", registry = "alt-registry", default-features = false, "#,
            r#"serde-dff4ba8e3ae991db = { package = "serde", version = "1", default-features = false, "#,
            // serde_derive only in the alt registry
            r#"serde_derive = { version = "1", registry = "alt-registry" }"#,
            // itoa only from the main registry
            r#"itoa = { version = "0.4", default-features = false }"#,
        ];

        for &needle in MATCH_STRINGS {
            assert!(
                output.contains(needle),
                "output did not contain string '{needle}', actual output follows:\n***\n{output}\n"
            );
        }
    }
}
