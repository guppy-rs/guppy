// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use guppy::platform::{Platform, PlatformSpec};
use iddqd::{IdOrdItem, IdOrdMap, id_upcast};
use indexmap::IndexMap;
use std::{collections::BTreeSet, sync::Arc};

/// An input platform a build is simulated on.
#[derive(Copy, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum InputPlatform {
    /// The platform-independent computation performed by a simulated build
    /// against the intersection of all platforms (i.e., where all
    /// target-specific dependencies evaluate to false).
    ///
    /// This corresponds to [`guppy::platform::PlatformSpec::Always`].
    // NOTE: For Ord purposes this must come first.
    Always,

    /// One of the configured platforms.
    Platform(InputPlatformIdx),
}

/// Identifies one of the platforms that a
/// [`HakariBuilder`](crate::HakariBuilder) was configured with.
///
/// Hakari simulates builds on each input platform separately. Look up a
/// platform with [`Hakari::input_platform`](crate::Hakari::input_platform).
#[derive(Copy, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct InputPlatformIdx(usize);

/// Which part of the output a set of dependencies goes in.
#[derive(Copy, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum OutputPlatform {
    /// The top-level, non-target-specific dependency sections, which apply to
    /// all platforms.
    ///
    /// This corresponds to [`InputPlatform::Always`], and transitively to
    /// [`guppy::platform::PlatformSpec::Always`].
    // NOTE: For Ord purposes this must come first (we write the
    // non-target-specific dependencies to the generated TOML first).
    Always,

    /// A `[target.<triple>]` section.
    Platform(OutputPlatformIdx),
}

/// Identifies a `[target.<triple>]` section in the output.
///
/// Hakari produces one `[target.<triple>]` section per distinct triple,
/// numbered by where the triple first appears in the list of input platforms.
/// An index exists for each distinct triple, even if the corresponding output
/// section is empty.
///
/// Look up an output triple with
/// [`Hakari::output_triple`](crate::Hakari::output_triple).
#[derive(Copy, Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct OutputPlatformIdx(usize);

#[derive(Clone, Debug, Default)]
pub(crate) struct PlatformMap {
    /// The platforms that the builder was configured with, in the order they
    /// were provided.
    configured: Vec<Arc<Platform>>,
    /// The platforms that hakari simulates builds on.
    inputs: IdOrdMap<InputPlatformEntry>,
    // Maps each output's triple to the input platforms that have that triple.
    //
    // The keys are strings rather than `Triple`s because Cargo identifies a
    // `[target.<triple>]` section only by name. Two custom `Triple`s can have
    // the same name and still not be equal.
    outputs: IndexMap<String, BTreeSet<InputPlatformIdx>>,
}

impl PlatformMap {
    pub(crate) fn new(configured: Vec<Arc<Platform>>) -> Self {
        let mut outputs: IndexMap<String, BTreeSet<InputPlatformIdx>> = IndexMap::new();
        let mut inputs = IdOrdMap::new();
        for platform in &configured {
            let output = outputs.entry(platform.triple_str().to_owned());
            let output_idx = OutputPlatformIdx(output.index());
            let idx = InputPlatformIdx(inputs.len());
            output.or_default().insert(idx);
            inputs
                .insert_unique(InputPlatformEntry {
                    idx,
                    platform: platform.clone(),
                    output_idx,
                })
                .expect("each input has its own index");
        }
        Self {
            configured,
            inputs,
            outputs,
        }
    }

    pub(crate) fn configured(&self) -> impl ExactSizeIterator<Item = &Arc<Platform>> + '_ {
        self.configured.iter()
    }

    pub(crate) fn inputs(&self) -> impl ExactSizeIterator<Item = InputPlatformIdx> + '_ {
        self.inputs.iter().map(|entry| entry.idx)
    }

    pub(crate) fn input_platform(&self, idx: InputPlatformIdx) -> Option<&Arc<Platform>> {
        self.inputs.get(&idx).map(|entry| &entry.platform)
    }

    pub(crate) fn platform_spec(&self, input: InputPlatform) -> PlatformSpec {
        match input {
            InputPlatform::Always => PlatformSpec::Always,
            InputPlatform::Platform(idx) => {
                PlatformSpec::from(self.input_entry(idx).platform.clone())
            }
        }
    }

    pub(crate) fn output_triple(&self, idx: OutputPlatformIdx) -> Option<&str> {
        self.outputs
            .get_index(idx.0)
            .map(|(triple, _)| triple.as_str())
    }

    pub(crate) fn output_for_input(&self, input: InputPlatform) -> OutputPlatform {
        match input {
            InputPlatform::Always => OutputPlatform::Always,
            InputPlatform::Platform(idx) => {
                OutputPlatform::Platform(self.input_entry(idx).output_idx)
            }
        }
    }

    pub(crate) fn inputs_for_output(&self, output: OutputPlatform) -> Vec<InputPlatform> {
        match output {
            OutputPlatform::Always => vec![InputPlatform::Always],
            OutputPlatform::Platform(idx) => self.outputs[idx.0]
                .iter()
                .map(|&input_idx| InputPlatform::Platform(input_idx))
                .collect(),
        }
    }

    /// Returns true if a different input platform has the same triple as this one,
    /// so that both are written to the same `[target.<triple>]` section.
    ///
    /// Repeats of the same platform don't count, since their builds are always the
    /// same.
    pub(crate) fn shares_output(&self, input: InputPlatform) -> bool {
        match input {
            InputPlatform::Always => false,
            InputPlatform::Platform(idx) => {
                let entry = self.input_entry(idx);
                self.outputs[entry.output_idx.0]
                    .iter()
                    .any(|&other_idx| self.input_entry(other_idx).platform != entry.platform)
            }
        }
    }

    fn input_entry(&self, idx: InputPlatformIdx) -> &InputPlatformEntry {
        self.inputs
            .get(&idx)
            .expect("input index came from this platform map")
    }
}

#[derive(Clone, Debug)]
struct InputPlatformEntry {
    idx: InputPlatformIdx,
    platform: Arc<Platform>,
    output_idx: OutputPlatformIdx,
}

impl IdOrdItem for InputPlatformEntry {
    type Key<'a> = InputPlatformIdx;

    fn key(&self) -> Self::Key<'_> {
        self.idx
    }

    id_upcast!();
}

#[cfg(test)]
mod tests {
    use super::*;
    use guppy::platform::TargetFeatures;

    #[test]
    fn repeated_triples_share_an_output() {
        let linux = platform("x86_64-unknown-linux-gnu", None);
        let mac = platform("aarch64-apple-darwin", None);
        let linux_flag = platform("x86_64-unknown-linux-gnu", Some("my_flag"));
        let windows = platform("x86_64-pc-windows-msvc", None);
        let platforms = [&linux, &mac, &linux_flag, &windows, &mac];
        let map = PlatformMap::new(platforms.into_iter().cloned().collect());

        let inputs: Vec<_> = map
            .inputs()
            .map(|idx| (idx, map.input_platform(idx).expect("index is valid")))
            .collect();
        assert_eq!(
            inputs,
            [
                (InputPlatformIdx(0), &linux),
                (InputPlatformIdx(1), &mac),
                (InputPlatformIdx(2), &linux_flag),
                (InputPlatformIdx(3), &windows),
                (InputPlatformIdx(4), &mac),
            ],
            "each configured platform is a separate input"
        );

        let outputs: Vec<_> = map
            .inputs()
            .map(|idx| map.output_for_input(InputPlatform::Platform(idx)))
            .collect();
        assert_eq!(
            outputs,
            [output(0), output(1), output(0), output(2), output(1),],
            "inputs with the same triple share an output, numbered by first appearance"
        );

        let by_output: Vec<_> = (0..3)
            .map(OutputPlatformIdx)
            .map(|idx| {
                let inputs = map.inputs_for_output(OutputPlatform::Platform(idx));
                (map.output_triple(idx), inputs)
            })
            .collect();
        assert_eq!(
            by_output,
            [
                (Some("x86_64-unknown-linux-gnu"), vec![input(0), input(2)]),
                (Some("aarch64-apple-darwin"), vec![input(1), input(4)]),
                (Some("x86_64-pc-windows-msvc"), vec![input(3)]),
            ],
            "each output has one triple, and knows all of its inputs"
        );
        assert_eq!(map.input_platform(InputPlatformIdx(5)), None);
        assert_eq!(map.output_triple(OutputPlatformIdx(3)), None);

        let shares_output: Vec<_> = map
            .inputs()
            .map(|idx| map.shares_output(InputPlatform::Platform(idx)))
            .collect();
        assert_eq!(
            shares_output,
            [true, false, true, false, false],
            "the Linux platforms are different, but the macOS platforms are the same"
        );
    }

    #[test]
    fn configured_platforms_are_listed_once() {
        let linux = platform("x86_64-unknown-linux-gnu", None);
        let linux_flag = platform("x86_64-unknown-linux-gnu", Some("my_flag"));
        let mac = platform("aarch64-apple-darwin", None);
        let platforms = vec![linux_flag.clone(), mac, linux, linux_flag];
        let map = PlatformMap::new(platforms.clone());
        let configured: Vec<_> = map.configured().cloned().collect();
        assert_eq!(configured, platforms, "the order and repeats are preserved");
    }

    #[test]
    fn always_has_its_own_output() {
        let linux = platform("x86_64-unknown-linux-gnu", None);
        for map in [PlatformMap::default(), PlatformMap::new(vec![linux])] {
            assert_eq!(
                map.output_for_input(InputPlatform::Always),
                OutputPlatform::Always
            );
            assert_eq!(
                map.inputs_for_output(OutputPlatform::Always),
                [InputPlatform::Always]
            );
            assert!(!map.shares_output(InputPlatform::Always));
        }
    }

    #[test]
    fn always_sorts_first() {
        assert!(InputPlatform::Always < input(0));
        assert!(OutputPlatform::Always < output(0));
    }

    fn input(idx: usize) -> InputPlatform {
        InputPlatform::Platform(InputPlatformIdx(idx))
    }

    fn output(idx: usize) -> OutputPlatform {
        OutputPlatform::Platform(OutputPlatformIdx(idx))
    }

    fn platform(triple: &'static str, flag: Option<&'static str>) -> Arc<Platform> {
        let mut platform = Platform::new(triple, TargetFeatures::Unknown).expect("triple is known");
        platform.add_cfgs(flag.map(|flag| flag.parse().expect("flag is a valid cfg")));
        Arc::new(platform)
    }
}
