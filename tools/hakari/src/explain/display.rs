// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use crate::{explain::HakariExplain, platforms::InputPlatform};
use guppy::{
    graph::{DependencyDirection, feature::StandardFeatures},
    platform::{Platform, TargetFeatures},
};
use itertools::Itertools;
use owo_colors::{OwoColorize, Style};
use std::{collections::BTreeSet, fmt};
use tabular::{Row, Table};

/// A display formatter for [`HakariExplain`].
///
/// Requires the `cli-support` feature.
#[derive(Clone, Debug)]
pub struct HakariExplainDisplay<'g, 'a, 'explain> {
    explain: &'explain HakariExplain<'g, 'a>,
    styles: Box<Styles>,
}

impl<'g, 'a, 'explain> HakariExplainDisplay<'g, 'a, 'explain> {
    pub(super) fn new(explain: &'explain HakariExplain<'g, 'a>) -> Self {
        Self {
            explain,
            styles: Box::default(),
        }
    }

    /// Adds ANSI color codes to the output.
    pub fn colorize(&mut self) -> &mut Self {
        self.styles.colorize();
        self
    }

    fn display_platform_str(&self, platform: InputPlatform, f: &mut fmt::Formatter) -> fmt::Result {
        match platform {
            InputPlatform::Platform(idx) => {
                let platform = self
                    .explain
                    .platforms
                    .input_platform(idx)
                    .expect("computed map's platforms are from this builder");
                let platform_display = PlatformDisplay { platform };
                write!(f, "{}", platform_display.style(self.styles.platform_style))
            }
            InputPlatform::Always => write!(f, "all"),
        }
    }
}

const DITTO_MARK: &str = "\"";

impl fmt::Display for HakariExplainDisplay<'_, '_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut table = Table::new("  {:^}  |  {:^}  {:^}  {:^}");
        // header row
        let row = Row::new()
            .with_ansi_cell("package".style(self.styles.header_style))
            .with_ansi_cell("include dev?".style(self.styles.header_style))
            .with_ansi_cell("features".style(self.styles.header_style))
            .with_ansi_cell("platform".style(self.styles.header_style));
        table.add_row(row);

        for (build_platform, explain_map) in self.explain.explain_maps() {
            for (&features, inner) in explain_map {
                let heading = format!(
                    "\non the {} platform, feature set {} was built by:\n",
                    build_platform.style(self.styles.build_platform_style),
                    FeatureDisplay { features }.style(self.styles.feature_style),
                );
                table.add_heading(heading);

                let package_set = self
                    .explain
                    .graph
                    .resolve_ids(inner.workspace_packages.keys().copied())
                    .expect("keys derived from package graph");

                // Print output in reverse dependency order within the workspace.
                for package_id in package_set.package_ids(DependencyDirection::Reverse) {
                    let inner_value = &inner.workspace_packages[package_id];

                    let name = inner_value.metadata.name();
                    let name_display = name.style(self.styles.package_name_style);
                    for (idx, (include_dev, standard_features, platform)) in
                        inner_value.sets.iter().enumerate()
                    {
                        let include_dev_display =
                            include_dev.display_with(&self.styles.star_style, |include_dev, f| {
                                match include_dev {
                                    true => write!(f, "{}", "yes".style(self.styles.yes_style)),
                                    false => write!(f, "{}", "no".style(self.styles.no_style)),
                                }
                            });
                        let features_display = standard_features.display_with(
                            &self.styles.star_style,
                            |features, f| {
                                let features_str = match features {
                                    StandardFeatures::None => "none",
                                    StandardFeatures::Default => "default",
                                    StandardFeatures::All => "all",
                                };
                                write!(
                                    f,
                                    "{}",
                                    features_str.style(self.styles.standard_features_style)
                                )
                            },
                        );

                        let platform_display = platform
                            .display_with(&self.styles.star_style, |&platform, f| {
                                self.display_platform_str(platform, f)
                            });

                        let mut row = Row::new();
                        if idx == 0 {
                            row.add_ansi_cell(&name_display);
                        } else {
                            row.add_ansi_cell(DITTO_MARK.style(self.styles.ditto_style));
                        }

                        row.add_ansi_cell(include_dev_display)
                            .add_ansi_cell(features_display)
                            .add_ansi_cell(platform_display);
                        table.add_row(row);
                    }
                }

                for (idx, platform) in inner.fixup_platforms.iter().enumerate() {
                    let mut row = Row::new();
                    if idx == 0 {
                        row.add_ansi_cell("post-compute fixup");
                    } else {
                        row.add_ansi_cell(DITTO_MARK.style(self.styles.ditto_style));
                    }

                    let platform_display = platform
                        .display_with(&self.styles.star_style, |&platform, f| {
                            self.display_platform_str(platform, f)
                        });

                    row.add_ansi_cell("-")
                        .add_ansi_cell("-")
                        .add_ansi_cell(platform_display);
                    table.add_row(row);
                }
            }
        }

        writeln!(f, "{table}")
    }
}

#[derive(Clone, Debug, Default)]
struct Styles {
    build_platform_style: Style,
    feature_style: Style,

    header_style: Style,
    package_name_style: Style,
    ditto_style: Style,
    star_style: Style,
    yes_style: Style,
    no_style: Style,
    standard_features_style: Style,
    platform_style: Style,
}

impl Styles {
    fn colorize(&mut self) {
        self.build_platform_style = Style::new().blue().bold();
        self.feature_style = Style::new().purple().bold();

        self.header_style = Style::new().bold();
        self.package_name_style = Style::new().bold();
        self.ditto_style = Style::new().dimmed();
        self.star_style = Style::new().dimmed();
        self.yes_style = Style::new().bright_green();
        self.no_style = Style::new().bright_red();
        self.standard_features_style = Style::new().bright_blue();
        self.platform_style = Style::new().yellow();
    }
}

/// Formats a platform for the "platform" column of the tables that `cargo
/// hakari explain` and `cargo hakari verify` print.
///
/// Any options that the platform sets, such as `--cfg` flags, are shown after
/// the triple:
///
/// ```text
/// aarch64-apple-darwin (flags: my_flag)
/// ```
#[derive(Clone, Debug)]
struct PlatformDisplay<'a> {
    platform: &'a Platform,
}

impl fmt::Display for PlatformDisplay<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.platform.triple_str())?;

        let mut options = Vec::new();
        let cfgs = self.platform.cfgs();
        if cfgs.len() > 0 {
            options.push(format!("flags: {}", cfgs.format(", ")));
        }
        match self.platform.target_features() {
            TargetFeatures::Unknown => {}
            TargetFeatures::All => options.push("target features: all".to_owned()),
            TargetFeatures::Features(features) if features.is_empty() => {
                options.push("target features: none".to_owned());
            }
            TargetFeatures::Features(features) => {
                options.push(format!("target features: {}", features.iter().format(", ")));
            }
            other => options.push(format!("target features: {other:?}")),
        }
        // Debug assertions are on by default -- only show this if they're off.
        if !self.platform.debug_assertions() {
            options.push("debug assertions: off".to_owned());
        }

        if !options.is_empty() {
            write!(f, " ({})", options.join("; "))?;
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
struct FeatureDisplay<'g, 'a> {
    features: &'a BTreeSet<&'g str>,
}

impl fmt::Display for FeatureDisplay<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.features.is_empty() {
            return write!(f, "(no features)");
        }

        for (position, feature) in self.features.iter().with_position() {
            if position.is_last {
                write!(f, "{feature}")?;
            } else {
                write!(f, "{feature}, ")?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platform_display_shows_debug_assertions() {
        let mut platform = Platform::new("x86_64-unknown-linux-gnu", TargetFeatures::Unknown)
            .expect("triple is known");
        for (debug_assertions, expected) in [
            (true, "x86_64-unknown-linux-gnu"),
            (false, "x86_64-unknown-linux-gnu (debug assertions: off)"),
        ] {
            platform.set_debug_assertions(debug_assertions);
            let display = PlatformDisplay {
                platform: &platform,
            };
            assert_eq!(display.to_string(), expected);
        }
    }
}
