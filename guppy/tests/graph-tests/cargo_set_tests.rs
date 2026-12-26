// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use fixtures::{
    json::{JsonFixture, METADATA_TARGETS1_TESTCRATE, METADATA_WEAK_NAMESPACED_ID},
    package_id,
};
use guppy::{
    DependencyKind,
    graph::{
        DependencyDirection, PackageGraph, PackageLink,
        cargo::{
            BuildPlatform, CargoLinkContext, CargoLinkVisitor, CargoOptions, CargoResolverVersion,
            CargoSet, InitialsPlatform,
        },
        feature::{FeatureSet, StandardFeatures},
    },
    platform::{EnabledTernary, Platform, PlatformSpec, TargetFeatures},
};
use std::collections::{BTreeSet, HashSet};

struct CargoLinkVisitorForTesting<'a, 'g> {
    /// Optional filter of `link`s.  If `None`, then all links are accepted.
    link_filter: Option<&'a dyn Fn(PackageLink<'g>) -> bool>,

    /// The name of the initial package if the visitor expects to be used with
    /// `CargoOptions::set_include_dev`, for checking
    /// `CargoLinkContext::considers_dev_deps`.
    include_dev_of: Option<&'a str>,

    /// The `trace` field stores `link`s that were passed to `fn visit_link`.
    /// The links are formatted as `"foo@1.2.3 => bar@4.5.6"`.
    /// The links are stored in the order of `fn visit_link` calls.
    trace: Vec<String>,

    /// Like `trace`, but also records the `BuildPlatform` each link was
    /// visited on.
    platform_trace: Vec<(BuildPlatform, String)>,

    /// The debug output of `platform_spec` and `build_dep_platform_spec` for
    /// each `BuildPlatform`. (`PlatformSpec` doesn't implement `Ord`.)
    platform_specs: BTreeSet<(BuildPlatform, String, String)>,
}

impl<'a, 'g> CargoLinkVisitorForTesting<'a, 'g> {
    fn new() -> Self {
        Self {
            link_filter: None,
            include_dev_of: None,
            trace: vec![],
            platform_trace: vec![],
            platform_specs: BTreeSet::new(),
        }
    }

    fn with_filter(f: &'a impl Fn(PackageLink<'g>) -> bool) -> Self {
        Self {
            link_filter: Some(f),
            include_dev_of: None,
            trace: vec![],
            platform_trace: vec![],
            platform_specs: BTreeSet::new(),
        }
    }

    fn with_include_dev_of(initial: &'a str) -> Self {
        Self {
            link_filter: None,
            include_dev_of: Some(initial),
            trace: vec![],
            platform_trace: vec![],
            platform_specs: BTreeSet::new(),
        }
    }
}

fn link_to_string(link: &PackageLink) -> String {
    format!(
        "{}@{} => {}@{}",
        link.from().name(),
        link.from().version(),
        link.to().name(),
        link.to().version(),
    )
}

fn links_to_strings<'g>(links: impl IntoIterator<Item = PackageLink<'g>>) -> Vec<String> {
    let mut result = links
        .into_iter()
        .map(|link| link_to_string(&link))
        .collect::<Vec<_>>();
    result.sort();
    result
}

impl<'g> CargoLinkVisitor<'g> for CargoLinkVisitorForTesting<'_, 'g> {
    fn visit_link(&mut self, cx: &CargoLinkContext<'_, 'g>, link: PackageLink<'g>) -> bool {
        let link_str = link_to_string(&link);

        // The context must return values consistent with what can be computed
        // from the link and options directly.
        assert_eq!(
            cx.considers_build_deps(&link),
            link.from().has_build_script(),
            "considers_build_deps for {link_str}",
        );
        assert_eq!(
            cx.considers_dev_deps(&link),
            self.include_dev_of == Some(link.from().name()),
            "considers_dev_deps for {link_str}",
        );
        assert_eq!(
            cx.package_context().direction(),
            DependencyDirection::Forward,
            "direction for {link_str}",
        );

        self.platform_specs.insert((
            cx.build_platform(),
            format!("{:?}", cx.platform_spec()),
            format!("{:?}", cx.build_dep_platform_spec()),
        ));
        self.trace.push(link_str.clone());
        self.platform_trace.push((cx.build_platform(), link_str));
        self.link_filter.map(|f| f(link)).unwrap_or(true)
    }
}

fn cargo_set_with_visitor<'g>(
    test_fixture: &'g JsonFixture,
    root_package_name: &str,
    visitor: &mut dyn CargoLinkVisitor<'g>,
) -> CargoSet<'g> {
    let cargo_options = CargoOptions::new();
    cargo_set_with_visitor_and_options(test_fixture, root_package_name, visitor, &cargo_options)
}

fn cargo_set_with_visitor_and_options<'g>(
    test_fixture: &'g JsonFixture,
    root_package_name: &str,
    visitor: &mut dyn CargoLinkVisitor<'g>,
    cargo_options: &CargoOptions<'_>,
) -> CargoSet<'g> {
    let package_graph = test_fixture.graph();

    let initials = package_graph
        .resolve_package_name(root_package_name)
        .to_feature_set(StandardFeatures::Default);
    let no_extra_features = package_graph
        .resolve_none()
        .to_feature_set(StandardFeatures::Default);

    CargoSet::with_cargo_link_visitor(initials, no_extra_features, visitor, cargo_options).unwrap()
}

/// Returns the links from `platform_trace` visited on `build_platform`,
/// sorted.
fn platform_trace_links(
    platform_trace: &[(BuildPlatform, String)],
    build_platform: BuildPlatform,
) -> Vec<String> {
    let mut result = platform_trace
        .iter()
        .filter(|(platform, _)| *platform == build_platform)
        .map(|(_, link)| link.clone())
        .collect::<Vec<_>>();
    result.sort();
    result
}

fn cargo_set_package_names(cargo_set: &CargoSet) -> Vec<String> {
    let mut result = cargo_set
        .target_features()
        .union(cargo_set.host_features())
        .packages_with_features(DependencyDirection::Forward)
        .map(|feature_list| feature_list.package().name().to_string())
        .collect::<Vec<_>>();
    result.sort();
    result
}

// Resolver versions 2 and 3 visit this link, but `region` is only enabled as a
// dev dependency.
const VISITED_BUT_NOT_ENABLED: &str = "datatest@0.4.2 => region@2.1.2";

// testcrate turns on datatest/unsafe_test_runner via a dev dependency.
const REGION_SUBTREE: [&str; 4] = ["bitflags", "libc", "mach", "region"];

#[test]
fn test_default_resolver_is_v3() {
    let mut v3_visitor = CargoLinkVisitorForTesting::new();
    let v3_set = cargo_set_with_visitor_and_options(
        JsonFixture::metadata1(),
        "testcrate",
        &mut v3_visitor,
        &CargoOptions::new(),
    );
    let v3_names = cargo_set_package_names(&v3_set)
        .into_iter()
        .collect::<HashSet<_>>();
    for name in REGION_SUBTREE {
        assert!(
            !v3_names.contains(name),
            "{name} is absent under the default resolver (v3 resolves \
             features identically to v2, and doesn't unify dev-dependency \
             features into a non-dev build)",
        );
    }

    let mut v1_options = CargoOptions::new();
    v1_options.set_resolver(CargoResolverVersion::V1);
    let mut v1_visitor = CargoLinkVisitorForTesting::new();
    let v1_set = cargo_set_with_visitor_and_options(
        JsonFixture::metadata1(),
        "testcrate",
        &mut v1_visitor,
        &v1_options,
    );
    let v1_names = cargo_set_package_names(&v1_set)
        .into_iter()
        .collect::<HashSet<_>>();
    for name in REGION_SUBTREE {
        assert!(
            v1_names.contains(name),
            "{name} is present under resolver v1, which unifies dev-dependency \
             features into a non-dev build",
        );
    }
}

/// The options that a `CargoSet` was built with can be read back through
/// `CargoSet::inputs`.
#[test]
fn test_cargo_options_accessors() {
    let graph = JsonFixture::metadata_builddep().graph();
    let omitted_id = graph
        .resolve_package_name("devdep")
        .package_ids(DependencyDirection::Forward)
        .next()
        .expect("devdep is in the graph");

    let mut opts = CargoOptions::new();
    opts.set_resolver(CargoResolverVersion::V1)
        .set_include_dev(true)
        .set_initials_platform(InitialsPlatform::ProcMacrosOnTarget)
        .set_target_platform(linux())
        .set_host_platform(windows())
        .add_omitted_packages([omitted_id]);
    let cargo_set = graph
        .resolve_workspace()
        .to_feature_set(StandardFeatures::Default)
        .into_cargo_set(&opts)
        .expect("cargo set built");

    let options = &cargo_set.inputs().options;
    assert_eq!(options.resolver(), CargoResolverVersion::V1);
    assert!(options.include_dev(), "dev-dependencies are included");
    assert_eq!(
        options.initials_platform(),
        InitialsPlatform::ProcMacrosOnTarget
    );
    // `PlatformSpec` doesn't implement `PartialEq`, so compare debug output.
    assert_eq!(
        format!("{:?}", options.target_platform()),
        format!("{:?}", PlatformSpec::from(linux()))
    );
    assert_eq!(
        format!("{:?}", options.host_platform()),
        format!("{:?}", PlatformSpec::from(windows()))
    );
    assert_eq!(options.omitted_packages().collect::<Vec<_>>(), [omitted_id]);
}

/// Only build dependencies of packages built for the target are evaluated
/// against a different platform from the one the package is built for.
#[test]
fn test_cargo_options_platform_for() {
    let mut opts = CargoOptions::new();
    opts.set_target_platform(linux())
        .set_host_platform(windows());

    // `PlatformSpec` doesn't implement `PartialEq` (because its variant
    // contains a Vec of platforms rather than a btree set or similar), so
    // compare debug output.
    let actual: Vec<_> = BuildPlatform::VALUES
        .iter()
        .flat_map(|&build_platform| {
            DependencyKind::VALUES
                .iter()
                .map(move |&kind| (build_platform, kind))
        })
        .map(|(build_platform, kind)| {
            let platform_spec = opts.platform_for(build_platform, kind);
            (build_platform, kind, format!("{platform_spec:?}"))
        })
        .collect();

    let target = format!("{:?}", PlatformSpec::from(linux()));
    let host = format!("{:?}", PlatformSpec::from(windows()));
    assert_ne!(target, host, "the target and host platforms are distinct");
    assert_eq!(
        actual,
        [
            (
                BuildPlatform::Target,
                DependencyKind::Normal,
                target.clone()
            ),
            (BuildPlatform::Target, DependencyKind::Development, target),
            (BuildPlatform::Target, DependencyKind::Build, host.clone()),
            (BuildPlatform::Host, DependencyKind::Normal, host.clone()),
            (
                BuildPlatform::Host,
                DependencyKind::Development,
                host.clone()
            ),
            (BuildPlatform::Host, DependencyKind::Build, host),
        ]
    );
}

#[test]
fn test_package_link_visitor_visits() {
    let mut visitor = CargoLinkVisitorForTesting::new();
    let cargo_set = cargo_set_with_visitor(JsonFixture::metadata1(), "testcrate", &mut visitor);
    assert_eq!(
        cargo_set_package_names(&cargo_set),
        vec![
            "aho-corasick",
            "ctor",
            "datatest",
            "datatest-derive",
            "dtoa",
            "lazy_static",
            "linked-hash-map",
            "memchr",
            "proc-macro2",
            "quote",
            "regex",
            "regex-syntax",
            "same-file",
            "serde",
            "serde_yaml",
            "syn",
            "testcrate",
            "thread_local",
            "unicode-xid",
            "version_check",
            "walkdir",
            "winapi",
            "winapi-i686-pc-windows-gnu",
            "winapi-util",
            "winapi-x86_64-pc-windows-gnu",
            "yaml-rust",
        ],
    );
    assert_eq!(
        visitor.trace,
        vec![
            "testcrate@0.1.0 => datatest@0.4.2",
            "datatest@0.4.2 => yaml-rust@0.4.3",
            "datatest@0.4.2 => walkdir@2.2.9",
            "datatest@0.4.2 => version_check@0.9.1",
            "datatest@0.4.2 => serde_yaml@0.8.9",
            "datatest@0.4.2 => serde@1.0.100",
            "datatest@0.4.2 => region@2.1.2",
            "datatest@0.4.2 => regex@1.3.1",
            "datatest@0.4.2 => datatest-derive@0.4.0",
            "datatest@0.4.2 => ctor@0.1.10",
            "regex@1.3.1 => thread_local@0.3.6",
            "regex@1.3.1 => regex-syntax@0.6.12",
            "regex@1.3.1 => memchr@2.2.1",
            "regex@1.3.1 => aho-corasick@0.7.6",
            "aho-corasick@0.7.6 => memchr@2.2.1",
            "thread_local@0.3.6 => lazy_static@1.4.0",
            "serde_yaml@0.8.9 => yaml-rust@0.4.3",
            "serde_yaml@0.8.9 => serde@1.0.100",
            "serde_yaml@0.8.9 => linked-hash-map@0.5.2",
            "serde_yaml@0.8.9 => dtoa@0.4.4",
            "yaml-rust@0.4.3 => linked-hash-map@0.5.2",
            "walkdir@2.2.9 => winapi-util@0.1.2",
            "walkdir@2.2.9 => winapi@0.3.8",
            "walkdir@2.2.9 => same-file@1.0.5",
            "same-file@1.0.5 => winapi-util@0.1.2",
            "winapi-util@0.1.2 => winapi@0.3.8",
            "winapi@0.3.8 => winapi-x86_64-pc-windows-gnu@0.4.0",
            "winapi@0.3.8 => winapi-i686-pc-windows-gnu@0.4.0",
            "ctor@0.1.10 => syn@1.0.5",
            "ctor@0.1.10 => quote@1.0.2",
            "quote@1.0.2 => proc-macro2@1.0.3",
            "proc-macro2@1.0.3 => unicode-xid@0.2.0",
            "syn@1.0.5 => unicode-xid@0.2.0",
            "syn@1.0.5 => quote@1.0.2",
            "syn@1.0.5 => proc-macro2@1.0.3",
            "datatest-derive@0.4.0 => syn@1.0.5",
            "datatest-derive@0.4.0 => quote@1.0.2",
            "datatest-derive@0.4.0 => proc-macro2@1.0.3",
        ],
    );

    let mut expected_trace = links_to_strings(
        cargo_set
            .proc_macro_links()
            .chain(cargo_set.build_dep_links())
            .chain(cargo_set.target_links())
            .chain(cargo_set.host_links()),
    );
    expected_trace.push(VISITED_BUT_NOT_ENABLED.to_owned());
    expected_trace.sort();
    let mut sorted_trace = visitor.trace.clone();
    sorted_trace.sort();
    assert_eq!(sorted_trace, expected_trace);

    assert_eq!(
        links_to_strings(cargo_set.proc_macro_links()),
        vec![
            "datatest@0.4.2 => ctor@0.1.10",
            "datatest@0.4.2 => datatest-derive@0.4.0",
        ],
    );
    assert_eq!(
        links_to_strings(cargo_set.build_dep_links()),
        vec!["datatest@0.4.2 => version_check@0.9.1",],
    );
    assert_eq!(
        links_to_strings(cargo_set.target_links()),
        vec![
            "aho-corasick@0.7.6 => memchr@2.2.1",
            "datatest@0.4.2 => regex@1.3.1",
            "datatest@0.4.2 => serde@1.0.100",
            "datatest@0.4.2 => serde_yaml@0.8.9",
            "datatest@0.4.2 => walkdir@2.2.9",
            "datatest@0.4.2 => yaml-rust@0.4.3",
            "regex@1.3.1 => aho-corasick@0.7.6",
            "regex@1.3.1 => memchr@2.2.1",
            "regex@1.3.1 => regex-syntax@0.6.12",
            "regex@1.3.1 => thread_local@0.3.6",
            "same-file@1.0.5 => winapi-util@0.1.2",
            "serde_yaml@0.8.9 => dtoa@0.4.4",
            "serde_yaml@0.8.9 => linked-hash-map@0.5.2",
            "serde_yaml@0.8.9 => serde@1.0.100",
            "serde_yaml@0.8.9 => yaml-rust@0.4.3",
            "testcrate@0.1.0 => datatest@0.4.2",
            "thread_local@0.3.6 => lazy_static@1.4.0",
            "walkdir@2.2.9 => same-file@1.0.5",
            "walkdir@2.2.9 => winapi-util@0.1.2",
            "walkdir@2.2.9 => winapi@0.3.8",
            "winapi-util@0.1.2 => winapi@0.3.8",
            "winapi@0.3.8 => winapi-i686-pc-windows-gnu@0.4.0",
            "winapi@0.3.8 => winapi-x86_64-pc-windows-gnu@0.4.0",
            "yaml-rust@0.4.3 => linked-hash-map@0.5.2",
        ],
    );
    assert_eq!(
        links_to_strings(cargo_set.host_links()),
        vec![
            "ctor@0.1.10 => quote@1.0.2",
            "ctor@0.1.10 => syn@1.0.5",
            "datatest-derive@0.4.0 => proc-macro2@1.0.3",
            "datatest-derive@0.4.0 => quote@1.0.2",
            "datatest-derive@0.4.0 => syn@1.0.5",
            "proc-macro2@1.0.3 => unicode-xid@0.2.0",
            "quote@1.0.2 => proc-macro2@1.0.3",
            "syn@1.0.5 => proc-macro2@1.0.3",
            "syn@1.0.5 => quote@1.0.2",
            "syn@1.0.5 => unicode-xid@0.2.0",
        ],
    );
}

#[test]
fn test_cargo_link_visitor_build_platforms() {
    let mut visitor = CargoLinkVisitorForTesting::new();
    let cargo_set = cargo_set_with_visitor(JsonFixture::metadata1(), "testcrate", &mut visitor);

    // testcrate has proc-macro and build deps, so both passes show up in the
    // trace.
    assert!(
        !platform_trace_links(&visitor.platform_trace, BuildPlatform::Host).is_empty(),
        "host pass visited at least one link",
    );
    assert!(
        !platform_trace_links(&visitor.platform_trace, BuildPlatform::Target).is_empty(),
        "target pass visited at least one link",
    );

    // The target trace also has visited-but-not-enabled links.
    let mut expected_target = links_to_strings(
        cargo_set
            .target_links()
            .chain(cargo_set.proc_macro_links())
            .chain(cargo_set.build_dep_links()),
    );
    expected_target.push(VISITED_BUT_NOT_ENABLED.to_owned());
    expected_target.sort();
    assert_eq!(
        platform_trace_links(&visitor.platform_trace, BuildPlatform::Target),
        expected_target,
    );
    assert_eq!(
        platform_trace_links(&visitor.platform_trace, BuildPlatform::Host),
        links_to_strings(cargo_set.host_links()),
    );
}

/// Build dependencies are evaluated against the host platform in both passes.
/// Other dependencies are evaluated against the platform of the current pass.
#[test]
fn test_cargo_link_visitor_platform_specs() {
    let mut opts = CargoOptions::new();
    opts.set_target_platform(linux())
        .set_host_platform(windows());

    let mut visitor = CargoLinkVisitorForTesting::new();
    cargo_set_with_visitor_and_options(JsonFixture::metadata1(), "testcrate", &mut visitor, &opts);

    let target = format!("{:?}", PlatformSpec::from(linux()));
    let host = format!("{:?}", PlatformSpec::from(windows()));
    assert_eq!(
        visitor.platform_specs,
        BTreeSet::from([
            (BuildPlatform::Target, target, host.clone()),
            (BuildPlatform::Host, host.clone(), host),
        ])
    );
}

#[test]
fn test_cargo_link_visitor_include_dev() {
    let mut visitor = CargoLinkVisitorForTesting::with_include_dev_of("testcrate");
    let mut cargo_options = CargoOptions::new();
    cargo_options.set_include_dev(true);
    let cargo_set = cargo_set_with_visitor_and_options(
        JsonFixture::metadata1(),
        "testcrate",
        &mut visitor,
        &cargo_options,
    );

    let host_links = platform_trace_links(&visitor.platform_trace, BuildPlatform::Host);
    let target_links = platform_trace_links(&visitor.platform_trace, BuildPlatform::Target);
    assert!(!host_links.is_empty());
    assert!(!target_links.is_empty());
    assert_eq!(
        platform_trace_links(&visitor.platform_trace, BuildPlatform::Host),
        links_to_strings(cargo_set.host_links()),
    );
}

/// With `InitialsPlatform::Host`, dev-dependencies of initials should be part of
/// `host_features`, not only of `host_links` and `host_direct_deps`.
#[test]
fn test_initials_platform_host_include_dev() {
    let graph = JsonFixture::metadata_builddep().graph();

    for resolver in [
        CargoResolverVersion::V1,
        CargoResolverVersion::V1Install,
        CargoResolverVersion::V2,
        CargoResolverVersion::V3,
    ] {
        let mut opts = CargoOptions::new();
        opts.set_resolver(resolver)
            .set_include_dev(true)
            .set_initials_platform(InitialsPlatform::Host);
        let cargo_set = graph
            .resolve_package_name("main")
            .to_feature_set(StandardFeatures::Default)
            .into_cargo_set(&opts)
            .expect("cargo set built");

        // devdep is an optional normal dependency of main which isn't enabled
        // here, so it is only included as a dev-dependency.
        let host_links = links_to_strings(cargo_set.host_links());
        assert!(
            host_links.contains(&"main@0.1.0 => devdep@0.1.0".to_owned()),
            "for {resolver:?}, main's dev-dependency is followed: {host_links:?}",
        );

        let expected_packages: HashSet<_> = [
            "builddep@0.1.0",
            "dash-both@0.1.0",
            "dash-req@0.1.0",
            "devdep@0.1.0",
            "hostuser@0.1.0",
            "main@0.1.0",
            "normaldep@0.1.0",
            "platdep@0.1.0",
            "pmdep@0.1.0",
            "reqbuilddep@0.1.0",
            "targetuser@0.1.0",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        assert_eq!(
            package_versions(cargo_set.host_features()),
            expected_packages,
            "for {resolver:?}, host features include main's dev-dependency",
        );

        let missing = cargo_set
            .host_direct_deps()
            .difference(&cargo_set.host_features().to_package_set());
        assert!(
            missing.is_empty(),
            "for {resolver:?}, host direct deps are a subset of host features: {missing:?}",
        );
    }
}

/// Dev-dependencies should only be followed for initials.
///
/// The `host-dev-deps` fixture has these dependencies:
///
/// ```text
/// app --[build]--> builddep --> lib --[dev]--> lib-devdep
///  |                             |
///  |                            [dev]
///  |                             v
///  +---------------------------> pm --[dev]--> pm-devdep
/// ```
///
/// `pm` is a proc macro.
#[test]
fn test_host_dev_deps() {
    struct Case {
        // Inputs
        initials: &'static [&'static str],
        platform: InitialsPlatform,
        // Expected links
        target_links: &'static [&'static str],
        host_links: &'static [&'static str],
    }

    let cases = [
        // pm and lib are only built as dependencies.
        Case {
            initials: &["app"],
            platform: InitialsPlatform::Standard,
            target_links: &["app@0.1.0 => builddep@0.1.0", "app@0.1.0 => pm@0.1.0"],
            host_links: &["builddep@0.1.0 => lib@0.1.0"],
        },
        Case {
            initials: &["pm"],
            platform: InitialsPlatform::Standard,
            target_links: &[],
            host_links: &["pm@0.1.0 => pm-devdep@0.1.0"],
        },
        Case {
            initials: &["pm"],
            platform: InitialsPlatform::ProcMacrosOnTarget,
            target_links: &["pm@0.1.0 => pm-devdep@0.1.0"],
            host_links: &["pm@0.1.0 => pm-devdep@0.1.0"],
        },
        // pm is only built as a dev-dependency of lib.
        Case {
            initials: &["lib"],
            platform: InitialsPlatform::Standard,
            target_links: &["lib@0.1.0 => lib-devdep@0.1.0", "lib@0.1.0 => pm@0.1.0"],
            host_links: &[],
        },
        Case {
            initials: &["lib"],
            platform: InitialsPlatform::Host,
            target_links: &[],
            host_links: &["lib@0.1.0 => lib-devdep@0.1.0", "lib@0.1.0 => pm@0.1.0"],
        },
        // pm is both an initial and a dependency of app.
        Case {
            initials: &["app", "pm"],
            platform: InitialsPlatform::Standard,
            target_links: &["app@0.1.0 => builddep@0.1.0", "app@0.1.0 => pm@0.1.0"],
            host_links: &["builddep@0.1.0 => lib@0.1.0", "pm@0.1.0 => pm-devdep@0.1.0"],
        },
        // lib is in both passes: the target pass because it's an initial, and the
        // host pass because app's build script uses it, through builddep.
        Case {
            initials: &["app", "lib"],
            platform: InitialsPlatform::Standard,
            target_links: &[
                "app@0.1.0 => builddep@0.1.0",
                "app@0.1.0 => pm@0.1.0",
                "lib@0.1.0 => lib-devdep@0.1.0",
                "lib@0.1.0 => pm@0.1.0",
            ],
            host_links: &["builddep@0.1.0 => lib@0.1.0"],
        },
    ];

    let graph = JsonFixture::metadata_host_dev_deps().graph();
    for case in cases {
        let mut cargo_options = CargoOptions::new();
        cargo_options
            .set_include_dev(true)
            .set_initials_platform(case.platform);
        let cargo_set = graph
            .resolve_workspace_names(case.initials)
            .unwrap()
            .to_feature_set(StandardFeatures::Default)
            .into_cargo_set(&cargo_options)
            .unwrap();

        let target_links = cargo_set
            .target_links()
            .chain(cargo_set.proc_macro_links())
            .chain(cargo_set.build_dep_links());
        assert_eq!(
            links_to_strings(target_links),
            case.target_links,
            "target links for {:?} with {:?}",
            case.initials,
            case.platform
        );
        assert_eq!(
            links_to_strings(cargo_set.host_links()),
            case.host_links,
            "host links for {:?} with {:?}",
            case.initials,
            case.platform
        );
    }
}

#[test]
fn test_package_link_visitor_filtering_normal_links_on_target() {
    let mut visitor = CargoLinkVisitorForTesting::with_filter(&|link| {
        // Remove `winapi` and `winapu-util` links.  This should transitively remove `winapi =>
        // winapi-x86_64-pc-windows-gnu` and `winapi => winapi-i686-pc-windows-gnu`.
        //
        // This filter is meant to test whether `CargoSet` algotithm consults the `visitor`
        // in all required cases.  The filter may or may not make sense in practice (here we
        // can pretend that we are filtering all packages that are only needed on Windows).
        !link.to().name().starts_with("winapi")
    });
    let cargo_set = cargo_set_with_visitor(JsonFixture::metadata1(), "testcrate", &mut visitor);

    // No `winapi...` packages (unlike in `test_package_link_visitor_visits`).
    let package_names = cargo_set_package_names(&cargo_set)
        .into_iter()
        .collect::<HashSet<_>>();
    assert!(!package_names.contains("winapi"));
    assert!(!package_names.contains("winapi-util"));

    // No `winapi...` => ... links (unlike in `test_package_link_visitor_visits`).
    let trace = visitor.trace.into_iter().collect::<HashSet<_>>();
    assert!(!trace.contains("winapi@0.3.8 => winapi-x86_64-pc-windows-gnu@0.4.0"));
    assert!(!trace.contains("winapi@0.3.8 => winapi-i686-pc-windows-gnu@0.4.0"));
    assert!(!trace.contains("winapi-util@0.1.2 => winapi@0.3.8"));

    // The visitor was asked about these links, but didn't accept them.
    // Therefore these links should be present in the `trace`, but missing from
    // the final `cargo_set`.
    let cargo_set_links = links_to_strings(cargo_set.target_links())
        .into_iter()
        .collect::<HashSet<_>>();
    assert!(!cargo_set_links.contains("walkdir@2.2.9 => winapi@0.3.8"));
    assert!(!cargo_set_links.contains("same-file@1.0.5 => winapi-util@0.1.2"));
    assert!(trace.contains("walkdir@2.2.9 => winapi@0.3.8"));
    assert!(trace.contains("same-file@1.0.5 => winapi-util@0.1.2"));
}

#[test]
fn test_package_link_visitor_filtering_build_links_on_target() {
    let mut visitor = CargoLinkVisitorForTesting::with_filter(&|link| {
        // Remove `datatest` => `version_check` build dependency.
        //
        // This filter is meant to test whether `CargoSet` algotithm consults the `visitor`
        // in all required cases.  The filter may or may not make sense in practice (here
        // the trimmed down graph would fail to build...).
        link.to().name() != "version_check"
    });
    let cargo_set = cargo_set_with_visitor(JsonFixture::metadata1(), "testcrate", &mut visitor);

    // No `version_check...` packages (unlike in `test_package_link_visitor_visits`).
    let package_names = cargo_set_package_names(&cargo_set)
        .into_iter()
        .collect::<HashSet<_>>();
    assert!(!package_names.contains("version_check"));

    // If `version_check` has transitive dependencies, then we would test here that
    // they were not visited/consulted by the `visitor`.

    // The visitor was asked about these links, but didn't accept them.
    // Therefore these links should be present in the `trace`, but missing from
    // the final `cargo_set`.
    let trace = visitor.trace.into_iter().collect::<HashSet<_>>();
    let cargo_set_links = links_to_strings(cargo_set.build_dep_links())
        .into_iter()
        .collect::<HashSet<_>>();
    assert!(!cargo_set_links.contains("datatest@0.4.2 => version_check@0.9.1"));
    dbg!(&trace);
    assert!(trace.contains("datatest@0.4.2 => version_check@0.9.1"));
}

#[test]
fn test_package_link_visitor_filtering_links_on_host() {
    let mut visitor = CargoLinkVisitorForTesting::with_filter(&|link| {
        // Remove dependencies of `ctor` and `datatest-derive` packages.  This should transitively
        // remove `proc-macro2`, `quote`, `syn`, and `unicode-xid` packages.
        //
        // This filter is meant to test whether `CargoSet` algotithm consults the `visitor`
        // in all required cases.  The filter may or may not make sense in practice (here
        // the trimmed down graph would fail to build...).
        link.from().name() != "ctor" && link.from().name() != "datatest-derive"
    });
    let cargo_set = cargo_set_with_visitor(JsonFixture::metadata1(), "testcrate", &mut visitor);

    // No `ctor` not `datatest-derive` dependencies (unlike in `test_package_link_visitor_visits`).
    let package_names = cargo_set_package_names(&cargo_set)
        .into_iter()
        .collect::<HashSet<_>>();
    assert!(!package_names.contains("proc-macro2"));
    assert!(!package_names.contains("quote"));
    assert!(!package_names.contains("syn"));
    assert!(!package_names.contains("unicode-xid"));

    // No `syn` => ... links (unlike in `test_package_link_visitor_visits`).
    // No `quote` => ... links (unlike in `test_package_link_visitor_visits`).
    // No `proc-macro2` ... => links (unlike in `test_package_link_visitor_visits`).
    let trace = visitor.trace.into_iter().collect::<HashSet<_>>();
    assert!(!trace.contains("syn@1.0.5 => unicode-xid@0.2.0"));
    assert!(!trace.contains("syn@1.0.5 => quote@1.0.2"));
    assert!(!trace.contains("syn@1.0.5 => proc-macro2@1.0.3"));
    assert!(!trace.contains("quote@1.0.2 => proc-macro2@1.0.3"));
    assert!(!trace.contains("proc-macro2@1.0.3 => unicode-xid@0.2.0"));

    // The visitor was asked about these links, but didn't accept them.
    // Therefore these links should be present in the `trace`, but missing from
    // the final `cargo_set`.
    let cargo_set_links = links_to_strings(cargo_set.host_links())
        .into_iter()
        .collect::<HashSet<_>>();
    assert!(!cargo_set_links.contains("ctor@0.1.10 => syn@1.0.5"));
    assert!(!cargo_set_links.contains("ctor@0.1.10 => quote@1.0.2"));
    assert!(!cargo_set_links.contains("datatest-derive@0.4.0 => syn@1.0.5"));
    assert!(!cargo_set_links.contains("datatest-derive@0.4.0 => quote@1.0.2"));
    assert!(!cargo_set_links.contains("datatest-derive@0.4.0 => proc-macro2@1.0.3"));
    assert!(trace.contains("ctor@0.1.10 => syn@1.0.5"));
    assert!(trace.contains("ctor@0.1.10 => quote@1.0.2"));
    assert!(trace.contains("datatest-derive@0.4.0 => syn@1.0.5"));
    assert!(trace.contains("datatest-derive@0.4.0 => quote@1.0.2"));
    assert!(trace.contains("datatest-derive@0.4.0 => proc-macro2@1.0.3"));
}

fn linux() -> Platform {
    Platform::new("x86_64-unknown-linux-gnu", TargetFeatures::Unknown).expect("known triple")
}

fn windows() -> Platform {
    Platform::new("x86_64-pc-windows-msvc", TargetFeatures::Unknown).expect("known triple")
}

fn package_versions(feature_set: &FeatureSet<'_>) -> HashSet<String> {
    feature_set
        .packages_with_features(DependencyDirection::Forward)
        .map(|feature_list| {
            let package = feature_list.package();
            format!("{}@{}", package.name(), package.version())
        })
        .collect()
}

fn platforms_cargo_set<'g>(
    graph: &'g PackageGraph,
    package_name: &str,
    features: StandardFeatures,
    include_dev: bool,
    host_platform: PlatformSpec,
    target_platform: PlatformSpec,
) -> CargoSet<'g> {
    let initials = graph
        .resolve_package_name(package_name)
        .to_feature_set(features);

    let mut opts = CargoOptions::new();
    opts.set_include_dev(include_dev)
        .set_host_platform(host_platform)
        .set_target_platform(target_platform);
    initials.into_cargo_set(&opts).expect("cargo set built")
}

#[test]
fn test_platforms_host_and_target_platform() {
    let graph = JsonFixture::metadata_targets1().graph();
    let targets1 = |target_platform| {
        platforms_cargo_set(
            graph,
            "testcrate-targets",
            StandardFeatures::Default,
            true,
            PlatformSpec::Always,
            target_platform,
        )
    };
    let all_packages = |cargo_set: &CargoSet| {
        package_versions(&cargo_set.target_features().union(cargo_set.host_features()))
    };

    let libra_graph = JsonFixture::metadata_libra().graph();
    // libz-sys has a build script, and its build dependency vcpkg is gated on
    // cfg(target_env = "msvc").
    let libz_sys_host = |host_platform| {
        let cargo_set = platforms_cargo_set(
            libra_graph,
            "libz-sys",
            StandardFeatures::Default,
            false,
            host_platform,
            PlatformSpec::Always,
        );
        package_versions(cargo_set.host_features())
    };
    let msvc_build_dep = "vcpkg@0.2.7";
    let unconditional_build_dep = "cc@1.0.45";

    let host_both = libz_sys_host(PlatformSpec::platforms([linux(), windows()]));
    assert!(
        host_both.contains(msvc_build_dep),
        "msvc-only build dep is on the host for Platforms([linux, windows]): {host_both:?}",
    );
    let host_linux = libz_sys_host(PlatformSpec::platforms([linux()]));
    assert!(
        !host_linux.contains(msvc_build_dep),
        "msvc-only build dep is not on the host for Platforms([linux]): {host_linux:?}",
    );
    assert!(
        host_linux.contains(unconditional_build_dep),
        "unconditional build dep is on the host for Platforms([linux]): {host_linux:?}",
    );
    let host_windows = libz_sys_host(PlatformSpec::platforms([windows()]));
    assert!(
        host_windows.contains(msvc_build_dep),
        "msvc-only build dep is on the host for Platforms([windows]): {host_windows:?}",
    );
    let host_empty = libz_sys_host(PlatformSpec::Platforms(vec![]));
    assert!(
        host_empty.is_empty(),
        "nothing is on the host for Platforms([]), not even cc: {host_empty:?}",
    );

    // lazy_static 0.1 is a Windows-only dev-dependency.
    let windows_only = "lazy_static@0.1.16";
    // lazy_static 0.2 is a non-Windows dependency.
    let non_windows_only = "lazy_static@0.2.11";

    let both = all_packages(&targets1(PlatformSpec::platforms([linux(), windows()])));
    assert!(
        both.contains(windows_only),
        "windows-only dep is included in Platforms([linux, windows]): {both:?}",
    );
    assert!(
        both.contains(non_windows_only),
        "non-windows dep is included in Platforms([linux, windows]): {both:?}",
    );

    let linux_only = all_packages(&targets1(PlatformSpec::platforms([linux()])));
    assert!(
        !linux_only.contains(windows_only),
        "windows-only dep is excluded from Platforms([linux]): {linux_only:?}",
    );
    assert!(
        linux_only.contains(non_windows_only),
        "non-windows dep is included in Platforms([linux]): {linux_only:?}",
    );

    let windows_only_set = all_packages(&targets1(PlatformSpec::platforms([windows()])));
    assert!(
        windows_only_set.contains(windows_only),
        "windows-only dep is included in Platforms([windows]): {windows_only_set:?}",
    );
    assert!(
        !windows_only_set.contains(non_windows_only),
        "non-windows dep is excluded from Platforms([windows]): {windows_only_set:?}",
    );

    // Platforms([]) disables all links, including unconditional ones like bytes
    // and lazy_static 1.x, so the result only consists of the initials.
    let empty_set = targets1(PlatformSpec::Platforms(vec![]));
    assert_eq!(
        package_versions(empty_set.target_features()),
        ["testcrate-targets@0.1.0".to_owned()].into_iter().collect(),
        "only the initials are on the target for Platforms([])",
    );
}

#[test]
fn test_platforms_optional_dep_status() {
    let graph = JsonFixture::metadata_targets1().graph();

    // There are no target features, so cfg(target_feature) is knowably false.
    let windows_no_features =
        Platform::new("x86_64-pc-windows-msvc", TargetFeatures::none()).expect("known triple");

    // testcrate-targets has a required build dep on dep-a gated on
    // cfg(target_feature = "sse"), which drives required_on below, and two
    // optional build deps gated on unix/sse combinations.
    let build_req = graph
        .metadata(&package_id(METADATA_TARGETS1_TESTCRATE))
        .expect("testcrate-targets is in the graph")
        .direct_links()
        .find(|link| link.to().name() == "dep-a")
        .expect("testcrate-targets depends on dep-a")
        .req_for_kind(DependencyKind::Build);
    let status = build_req.status();

    let both = PlatformSpec::platforms([linux(), windows_no_features.clone()]);
    assert_eq!(
        status.required_on(&both),
        EnabledTernary::Unknown,
        "required status is unknown on the union (linux unknown, windows disabled)",
    );
    assert_eq!(
        status.enabled_on(&both),
        EnabledTernary::Enabled,
        "the optional build dep is enabled on the union via linux",
    );
    assert_eq!(
        status.enabled_on(&PlatformSpec::platforms([windows_no_features])),
        EnabledTernary::Disabled,
        "the optional build dep is disabled on Platforms([windows])",
    );
    assert_eq!(
        status.enabled_on(&PlatformSpec::Platforms(vec![])),
        EnabledTernary::Disabled,
        "the optional build dep is disabled on the empty union",
    );
}

#[test]
fn test_platforms_optional_deps_in_cargo_set() {
    // tinyvec is optional and cfg(windows)-gated.
    let graph = JsonFixture::metadata_weak_namespaced_features().graph();
    let tinyvec = "tinyvec@1.5.1";
    let target_packages = |target_platform| {
        let cargo_set = platforms_cargo_set(
            graph,
            "namespaced-weak",
            StandardFeatures::All,
            false,
            PlatformSpec::Always,
            target_platform,
        );
        package_versions(cargo_set.target_features())
    };

    let tinyvec_req = graph
        .metadata(&package_id(METADATA_WEAK_NAMESPACED_ID))
        .expect("namespaced-weak is in the graph")
        .direct_links()
        .find(|link| link.to().name() == "tinyvec")
        .expect("namespaced-weak depends on tinyvec")
        .req_for_kind(DependencyKind::Normal);
    assert_eq!(
        tinyvec_req
            .status()
            .required_on(&PlatformSpec::platforms([linux(), windows()])),
        EnabledTernary::Disabled,
        "tinyvec is never required, so inclusion comes from the optional half",
    );

    let both = target_packages(PlatformSpec::platforms([linux(), windows()]));
    assert!(
        both.contains(tinyvec),
        "optional windows dep is included in Platforms([linux, windows]): {both:?}",
    );

    let windows_only = target_packages(PlatformSpec::platforms([windows()]));
    assert!(
        windows_only.contains(tinyvec),
        "optional windows dep is included in Platforms([windows]): {windows_only:?}",
    );

    let linux_only = target_packages(PlatformSpec::platforms([linux()]));
    assert!(
        !linux_only.contains(tinyvec),
        "optional windows dep is excluded from Platforms([linux]): {linux_only:?}",
    );
}

#[test]
fn test_key_value_cfg_dependency() {
    // In this fixture, `main` depends on `platdep` and `pmdep` on Unix. Change
    // that to:
    //
    // [target.'cfg(foo = "bar")'.dependencies]
    // platdep = { path = "../platdep" }
    // pmdep = { path = "../pmdep" }
    //
    // `pmdep` is a proc macro, so it's never built for the target.
    let json = JsonFixture::metadata_builddep()
        .json()
        .replace(r#""cfg(unix)""#, r#""cfg(foo = \"bar\")""#);
    let graph = PackageGraph::from_json(json).expect("patched metadata is valid");
    let target_packages = |platform: Platform| {
        let cargo_set = platforms_cargo_set(
            &graph,
            "main",
            StandardFeatures::None,
            false,
            PlatformSpec::from(linux()),
            PlatformSpec::from(platform),
        );
        package_versions(cargo_set.target_features())
    };

    let without_cfg = target_packages(linux());
    let mut linux_with_cfg = linux();
    linux_with_cfg.add_cfgs(["foo=\"bar\"".parse().expect("cfg is valid")]);
    let with_cfg = target_packages(linux_with_cfg);

    let mut expected = without_cfg.clone();
    assert!(
        expected.insert("platdep@0.1.0".to_owned()),
        "platdep isn't built without the cfg: {without_cfg:?}"
    );
    assert_eq!(with_cfg, expected, "platdep is built with the cfg");
}
