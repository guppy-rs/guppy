// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

//! Tests for dependencies on one package under names that differ only in `-`
//! versus `_`.
//!
//! Cargo lets a package declare the same dependency under both names, and
//! merges them into one resolved dependency. But features refer to a
//! dependency by its exact name, so each name only covers its own
//! declarations.
//!
//! The `builddep` fixture's `main` has a build script. The parts of its
//! manifest exercised here are:
//!
//! ```toml
//! [features]
//! dash-req-colon = ["dep:dash_req"]
//! dash-req-slash = ["dash-req/std"]
//! dash-req-underscore-slash = ["dash_req/std"]
//! dash-req-underscore-weak = ["dash_req?/std"]
//! dash-opt-colon = ["dep:dash-opt"]
//! dash-opt-underscore-colon = ["dep:dash_opt"]
//! dash-opt-slash = ["dash-opt/std"]
//! dash-opt-underscore-slash = ["dash_opt/std"]
//! dash-opt-weak = ["dash-opt?/std"]
//! dash-opt-underscore-weak = ["dash_opt?/std"]
//! dash-opt-both-slash = ["dash-opt/std", "dash_opt/std"]
//! dash-opt-slash-and-weak = ["dash-opt/std", "dash_opt?/std"]
//! dash-both-slash = ["dash-both/std"]
//! dash-both-underscore-slash = ["dash_both/std"]
//!
//! [dependencies]
//! dash-req = { path = "../dash-req" }
//! dash-opt = { path = "../dash-opt", optional = true }
//! dash-both = { path = "../dash-both" }
//!
//! [build-dependencies]
//! dash_req = { path = "../dash-req", package = "dash-req", optional = true, features = ["alloc"] }
//! dash_opt = { path = "../dash-opt", package = "dash-opt", optional = true, features = ["alloc"] }
//! dash_both = { path = "../dash-both", package = "dash-both", features = ["alloc"] }
//! ```
//!
//! `dash-req`, `dash-opt` and `dash-both` each have features `alloc = []` and
//! `std = ["alloc"]`.
//!
//! The expected results were obtained from Cargo 1.101.0 with
//! `cargo build --unit-graph -Z unstable-options`.

use crate::feature_helpers::{CargoResolutionCase, VisitStatus};
use fixtures::{
    json::{self, JsonFixture},
    package_id,
};
use guppy::graph::cargo::CargoResolverVersion;

#[rustfmt::skip]
static CASES: &[CargoResolutionCase] = &[
    // With no features enabled, only the required declaration of `dash-req`
    // applies.
    CargoResolutionCase::new(&[])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("")),
            (json::METADATA_BUILDDEP_DASH_REQ,       Some("")),
            (json::METADATA_BUILDDEP_DASH_OPT,       None),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_REQ,       None),
            (json::METADATA_BUILDDEP_DASH_OPT,       None),
        ]),

    // [features]
    // dash-req-colon = ["dep:dash_req"]
    //
    // The build dependency turns on `alloc`.
    CargoResolutionCase::new(&["dash-req-colon"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-req-colon dep:dash_req")),
            (json::METADATA_BUILDDEP_DASH_REQ,       Some("")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_REQ,       Some("alloc")),
        ]),

    // The v1 resolver unifies features across the target and the host.
    CargoResolutionCase::new(&["dash-req-colon"])
        .resolver(CargoResolverVersion::V1)
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-req-colon dep:dash_req")),
            (json::METADATA_BUILDDEP_DASH_REQ,       Some("alloc")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_REQ,       Some("alloc")),
        ]),

    // [features]
    // dash-req-slash = ["dash-req/std"]
    //
    // This is the name of the required declaration, so the optional one stays
    // off.
    CargoResolutionCase::new(&["dash-req-slash"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-req-slash")),
            (json::METADATA_BUILDDEP_DASH_REQ,       Some("alloc std")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_REQ,       None),
        ]),

    // [features]
    // dash-req-underscore-slash = ["dash_req/std"]
    //
    // This is the name of the optional declaration, so `std` is only turned on
    // for the host.
    CargoResolutionCase::new(&["dash-req-underscore-slash"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-req-underscore-slash dep:dash_req")),
            (json::METADATA_BUILDDEP_DASH_REQ,       Some("")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_REQ,       Some("alloc std")),
        ]),

    CargoResolutionCase::new(&["dash-req-underscore-slash"])
        .resolver(CargoResolverVersion::V1)
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-req-underscore-slash dep:dash_req")),
            (json::METADATA_BUILDDEP_DASH_REQ,       Some("alloc std")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_REQ,       Some("alloc std")),
        ]),

    // [features]
    // dash-req-underscore-weak = ["dash_req?/std"]
    //
    // This does nothing until `dep:dash_req` is activated.
    CargoResolutionCase::new(&["dash-req-underscore-weak"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-req-underscore-weak")),
            (json::METADATA_BUILDDEP_DASH_REQ,       Some("")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_REQ,       None),
        ]),

    CargoResolutionCase::new(&["dash-req-underscore-weak", "dash-req-colon"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-req-colon dash-req-underscore-weak dep:dash_req")),
            (json::METADATA_BUILDDEP_DASH_REQ,       Some("")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_REQ,       Some("alloc std")),
        ]),

    // [features]
    // dash-opt-colon = ["dep:dash-opt"]
    // dash-opt-underscore-colon = ["dep:dash_opt"]
    //
    // The two names are activated separately.
    CargoResolutionCase::new(&["dash-opt-colon"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-opt-colon dep:dash-opt")),
            (json::METADATA_BUILDDEP_DASH_OPT,       Some("")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_OPT,       None),
        ]),

    CargoResolutionCase::new(&["dash-opt-underscore-colon"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-opt-underscore-colon dep:dash_opt")),
            (json::METADATA_BUILDDEP_DASH_OPT,       None),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_OPT,       Some("alloc")),
        ]),

    // [features]
    // dash-opt-slash = ["dash-opt/std"]
    // dash-opt-underscore-slash = ["dash_opt/std"]
    CargoResolutionCase::new(&["dash-opt-slash"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-opt-slash dep:dash-opt")),
            (json::METADATA_BUILDDEP_DASH_OPT,       Some("alloc std")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_OPT,       None),
        ]),

    CargoResolutionCase::new(&["dash-opt-underscore-slash"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-opt-underscore-slash dep:dash_opt")),
            (json::METADATA_BUILDDEP_DASH_OPT,       None),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_OPT,       Some("alloc std")),
        ]),

    // [features]
    // dash-opt-weak = ["dash-opt?/std"]
    // dash-opt-underscore-weak = ["dash_opt?/std"]
    //
    // Activating one name does not release a weak feature of the other name.
    CargoResolutionCase::new(&["dash-opt-weak", "dash-opt-underscore-colon"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-opt-underscore-colon dash-opt-weak dep:dash_opt")),
            (json::METADATA_BUILDDEP_DASH_OPT,       None),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_OPT,       Some("alloc")),
        ]),

    CargoResolutionCase::new(&["dash-opt-underscore-weak", "dash-opt-colon"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-opt-colon dash-opt-underscore-weak dep:dash-opt")),
            (json::METADATA_BUILDDEP_DASH_OPT,       Some("")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_OPT,       None),
        ]),

    CargoResolutionCase::new(&["dash-opt-weak", "dash-opt-colon"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-opt-colon dash-opt-weak dep:dash-opt")),
            (json::METADATA_BUILDDEP_DASH_OPT,       Some("alloc std")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_OPT,       None),
        ]),

    // [features]
    // dash-opt-both-slash = ["dash-opt/std", "dash_opt/std"]
    //
    // Both entries lead from the same feature to `dash-opt/std`, but they apply
    // to different declarations.
    CargoResolutionCase::new(&["dash-opt-both-slash"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-opt-both-slash dep:dash-opt dep:dash_opt")),
            (json::METADATA_BUILDDEP_DASH_OPT,       Some("alloc std")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_OPT,       Some("alloc std")),
        ]),

    // [features]
    // dash-opt-slash-and-weak = ["dash-opt/std", "dash_opt?/std"]
    //
    // The first entry is not weak, but the second one still is.
    CargoResolutionCase::new(&["dash-opt-slash-and-weak"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-opt-slash-and-weak dep:dash-opt")),
            (json::METADATA_BUILDDEP_DASH_OPT,       Some("alloc std")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_OPT,       None),
        ]),

    CargoResolutionCase::new(&["dash-opt-slash-and-weak", "dash-opt-underscore-colon"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-opt-slash-and-weak dash-opt-underscore-colon dep:dash-opt dep:dash_opt")),
            (json::METADATA_BUILDDEP_DASH_OPT,       Some("alloc std")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_OPT,       Some("alloc std")),
        ]),

    // With no features enabled, each declaration of `dash-both` only gets its
    // own features.
    CargoResolutionCase::new(&[])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,          Some("")),
            (json::METADATA_BUILDDEP_DASH_BOTH,     Some("")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_BOTH,     Some("alloc")),
        ]),

    // [features]
    // dash-both-slash = ["dash-both/std"]
    CargoResolutionCase::new(&["dash-both-slash"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-both-slash")),
            (json::METADATA_BUILDDEP_DASH_BOTH,      Some("alloc std")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_BOTH,      Some("alloc")),
        ]),

    // [features]
    // dash-both-underscore-slash = ["dash_both/std"]
    CargoResolutionCase::new(&["dash-both-underscore-slash"])
        .target_expected(&[
            (json::METADATA_BUILDDEP_MAIN,           Some("dash-both-underscore-slash")),
            (json::METADATA_BUILDDEP_DASH_BOTH,      Some("")),
        ])
        .host_expected(&[
            (json::METADATA_BUILDDEP_DASH_BOTH,      Some("alloc std")),
        ]),
];

#[test]
fn resolution_matches_cargo() {
    let graph = JsonFixture::metadata_builddep().graph();
    for case in CASES {
        case.check(graph, json::METADATA_BUILDDEP_MAIN, "");
    }
}

/// A `PackageLink` covers the declarations under both names.
#[test]
fn package_link_covers_both_names() {
    let graph = JsonFixture::metadata_builddep().graph();
    let main = graph
        .metadata(&package_id(json::METADATA_BUILDDEP_MAIN))
        .expect("valid package ID");
    let link = main
        .link_to(&package_id(json::METADATA_BUILDDEP_DASH_REQ))
        .expect("valid package ID")
        .expect("main depends on dash-req");

    let normal = link.normal();
    assert_eq!(
        VisitStatus::new(normal.status().required_status()),
        VisitStatus::Always
    );
    assert_eq!(
        VisitStatus::new(normal.status().optional_status()),
        VisitStatus::Never
    );
    assert_eq!(normal.features().collect::<Vec<_>>(), Vec::<&str>::new());

    let build = link.build();
    assert_eq!(
        VisitStatus::new(build.status().required_status()),
        VisitStatus::Never
    );
    assert_eq!(
        VisitStatus::new(build.status().optional_status()),
        VisitStatus::Always
    );
    assert_eq!(build.features().collect::<Vec<_>>(), ["alloc"]);

    assert!(!link.dev().is_present());
}
