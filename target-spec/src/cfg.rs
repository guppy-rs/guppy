// Copyright (c) The cargo-guppy Contributors
// SPDX-License-Identifier: MIT OR Apache-2.0

use crate::{
    errors::{CfgError, CfgErrorKind},
    spec::boolean_literal,
};
use cfg_expr::{Expression, Predicate};
use std::{fmt, str::FromStr};

/// A custom cfg, such as `tokio_unstable` or `getrandom_backend="custom"`.
///
/// `cfg()` expressions, as in `#[cfg(unix)]` or
/// `[target.'cfg(unix)'.dependencies]`, check which cfgs are set. Some cfgs are
/// built in: for example, `unix` is set when building for a Unix platform. You
/// can also define your own, called _custom cfgs_, by passing `--cfg` into
/// rustc. This is usually done through `RUSTFLAGS`.
///
/// For example, this command sets `tokio_unstable` in both rustc and Cargo, so
/// that `cfg(tokio_unstable)` is true:
///
/// ```sh
/// RUSTFLAGS='--cfg tokio_unstable' cargo build
/// ```
///
/// A [`Platform`](crate::Platform) created from a triple doesn't have any
/// custom cfgs set. To set them on a platform, use
/// [`Platform::add_cfgs`](crate::Platform::add_cfgs).
///
/// ## String format
///
/// A `Cfg` can be parsed from a string. There are two different formats:
///
/// * `foo` is a name. It makes `cfg(foo)` true.
/// * `foo="bar"` is a key and a value. It makes `cfg(foo = "bar")` true.
///
/// Like Cargo, the parser ignores whitespace around the `=` and on either end,
/// and reads the raw identifier `r#foo` as `foo`. For example, `foo = "bar"` is
/// parsed and displayed as `foo="bar"`.
///
/// Backslashes in a value aren't escapes, so `foo="a\b"` has a single backslash
/// in it. This matches how `cfg()` expressions in `Cargo.toml` work. But they
/// are escapes in rustc's `--cfg` option, where you'd write the same cfg as
/// `--cfg 'foo="a\\b"'`. (This is an edge case that most people are unlikely to
/// hit.)
///
/// ## Examples
///
/// ```
/// use target_spec::{Cfg, errors::CfgErrorKind};
///
/// let cfg: Cfg = "tokio_unstable".parse().unwrap();
/// match &cfg {
///     Cfg::Name(name) => assert_eq!(name.as_str(), "tokio_unstable"),
///     Cfg::KeyValue(_) => unreachable!("this is a name"),
/// }
///
/// let cfg: Cfg = "getrandom_backend=\"custom\"".parse().unwrap();
/// match &cfg {
///     Cfg::Name(_) => unreachable!("this is a key-value pair"),
///     Cfg::KeyValue(pair) => {
///         assert_eq!(pair.key(), "getrandom_backend");
///         assert_eq!(pair.value(), "custom");
///     }
/// }
///
/// let error = "unix".parse::<Cfg>().unwrap_err();
/// assert_eq!(error.kind(), &CfgErrorKind::Builtin);
/// ```
///
/// A `Cfg` can also be created from its parts:
///
/// ```
/// use target_spec::{Cfg, CfgKeyValue, CfgName};
///
/// let cfg = Cfg::Name(CfgName::new("tokio_unstable").unwrap());
/// assert_eq!(cfg.to_string(), "tokio_unstable");
///
/// // For CfgKeyValue, pass in the value without quotes.
/// let cfg = Cfg::KeyValue(CfgKeyValue::new("foo", "bar").unwrap());
/// assert_eq!(cfg.to_string(), "foo=\"bar\"");
/// ```
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum Cfg {
    /// A name without a value, such as `tokio_unstable`.
    Name(CfgName),

    /// A key and a value, such as `foo="bar"`.
    ///
    /// Setting `foo="bar"` makes `cfg(foo = "bar")` true, but not `cfg(foo)`. A
    /// key is also allowed to have several values at once: if `foo="bar"` and
    /// `foo="baz"` are both set, `cfg(foo = "bar")` and `cfg(foo = "baz")` are
    /// both true.
    KeyValue(CfgKeyValue),
}

impl FromStr for Cfg {
    type Err = CfgError;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        let result = match input.split_once('=') {
            None => CfgName::new(parse_identifier(input)).map(Cfg::Name),
            Some((key, quoted_value)) => {
                let value = quoted_value
                    .trim_ascii()
                    .strip_prefix('"')
                    .and_then(|value| value.strip_suffix('"'))
                    .ok_or_else(|| CfgError::new(input, CfgErrorKind::InvalidQuoting))?;
                CfgKeyValue::new(parse_identifier(key), value).map(Cfg::KeyValue)
            }
        };
        result.map_err(|error| CfgError::new(input, error.kind().clone()))
    }
}

impl fmt::Display for Cfg {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Cfg::Name(name) => name.fmt(f),
            Cfg::KeyValue(pair) => pair.fmt(f),
        }
    }
}

/// The name in a [`Cfg::Name`], such as `tokio_unstable`.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CfgName(Box<str>);

impl CfgName {
    /// Creates a new `CfgName`.
    ///
    /// Returns an error if the name isn't allowed, for example `unix` (which is
    /// builtin) or `test-flag` (which has a hyphen in it). For all the
    /// reasons, see [`CfgErrorKind`].
    pub fn new(name: impl Into<Box<str>>) -> Result<Self, CfgError> {
        let name = name.into();
        match check_name(&name) {
            Ok(()) => Ok(Self(name)),
            Err(kind) => Err(CfgError::new(name, kind)),
        }
    }

    /// Returns the name as a string.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CfgName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The key and value in a [`Cfg::KeyValue`], such as `foo="bar"`.
#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct CfgKeyValue {
    key: Box<str>,
    value: Box<str>,
}

impl CfgKeyValue {
    /// Creates a new `CfgKeyValue`.
    ///
    /// Pass in the value without quotes around it: for example,
    /// `CfgKeyValue::new("foo", "bar")` creates `foo="bar"`.
    ///
    /// Returns an error if the key or value isn't allowed, for example if the
    /// key is `target_os` or the value contains a double quote. For all the
    /// reasons, see [`CfgErrorKind`].
    pub fn new(key: impl Into<Box<str>>, value: impl Into<Box<str>>) -> Result<Self, CfgError> {
        let pair = Self {
            key: key.into(),
            value: value.into(),
        };
        match check_key_value(&pair.key, &pair.value) {
            Ok(()) => Ok(pair),
            Err(kind) => Err(CfgError::new(pair.to_string(), kind)),
        }
    }

    ///  Returns the key.
    pub fn key(&self) -> &str {
        &self.key
    }

    /// Returns the value, without quotes around it.
    pub fn value(&self) -> &str {
        &self.value
    }
}

impl fmt::Display for CfgKeyValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}=\"{}\"", self.key, self.value)
    }
}

fn parse_identifier(input: &str) -> &str {
    let input = input.trim_ascii();
    input.strip_prefix("r#").unwrap_or(input)
}

fn check_name(name: &str) -> Result<(), CfgErrorKind> {
    check_identifier(name)?;
    let expression =
        Expression::parse(&format!("cfg({name})")).map_err(|_| CfgErrorKind::Unsupported)?;
    if expression.predicates().eq([Predicate::Flag(name)]) && boolean_literal(name).is_none() {
        Ok(())
    } else {
        Err(CfgErrorKind::Builtin)
    }
}

fn check_key_value(key: &str, value: &str) -> Result<(), CfgErrorKind> {
    check_identifier(key)?;
    check_value(value)?;
    let expression = Expression::parse(&format!("cfg({key} = \"{value}\")"))
        .map_err(|_| CfgErrorKind::Unsupported)?;
    // cfg-expr parses `feature = "foo"` as a `Feature` predicate, not a
    // `KeyValue` one. We accept that too, because Cargo evaluates `cfg(feature
    // = "foo")` to true if `--cfg 'feature="foo"'` is passed into rustc.
    let is_custom = expression
        .predicates()
        .eq([Predicate::KeyValue { key, val: value }])
        || expression.predicates().eq([Predicate::Feature(value)]);
    if is_custom {
        Ok(())
    } else {
        Err(CfgErrorKind::Builtin)
    }
}

fn check_identifier(name: &str) -> Result<(), CfgErrorKind> {
    // We don't allow non-ASCII identifiers such as `é`. rustc accepts them, but
    // Cargo and cfg-expr can't parse them in cfg() expressions.
    let is_identifier = !name.is_empty()
        && !name.starts_with(|c: char| c.is_ascii_digit())
        && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    if !is_identifier {
        return Err(CfgErrorKind::InvalidName);
    }

    // Since Rust 1.93, `rustc --cfg` rejects `_`, `crate`, `self`, `Self` and
    // `super`, even as raw identifiers like `r#self`. We allow other keywords
    // because rustc accepts their raw forms, as in `--cfg r#fn`.
    match name {
        "_" | "crate" | "self" | "Self" | "super" => Err(CfgErrorKind::Keyword),
        _ => Ok(()),
    }
}

fn check_value(value: &str) -> Result<(), CfgErrorKind> {
    // We reject a double quote or a newline in a value, even though rustc
    // accepts them when escaped, as in `--cfg 'foo="a\"b"'`. With such a value,
    // `rustc --print=cfg` prints it without the escape, and Cargo then fails to
    // parse that output.
    if value.contains(['"', '\n']) {
        Err(CfgErrorKind::InvalidValue)
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn valid_names() {
        let names = [
            "foo",
            "_foo",
            "__",
            "Foo2",
            "tokio_unstable",
            "miri",
            // These look like built-in names, but aren't.
            "Unix",
            "unix_",
            "target",
            "True",
            "cfg",
            // Cargo accepts these keywords in cfg() expressions, and rustc can
            // set them with raw identifiers.
            "async",
            "fn",
        ];
        for name in names {
            let cfg_name = CfgName(name.into());
            assert_eq!(CfgName::new(name), Ok(cfg_name.clone()), "for {name:?}");
            assert_eq!(cfg_name.as_str(), name);

            let cfg = Cfg::Name(cfg_name);
            assert_eq!(name.parse(), Ok(cfg.clone()), "for {name:?}");
            assert_eq!(cfg.to_string(), name);
        }
    }

    #[test]
    fn valid_key_values() {
        let cases = [
            (r#"foo="bar""#, "foo", "bar"),
            (r#"_foo2="bar""#, "_foo2", "bar"),
            (r#"foo="""#, "foo", ""),
            (r#"foo=" a b ""#, "foo", " a b "),
            (r#"foo="a=b""#, "foo", "a=b"),
            (r#"foo="a,b)""#, "foo", "a,b)"),
            ("foo=\"\u{e9}\"", "foo", "\u{e9}"),
            // Backslashes aren't escapes.
            (r#"foo="a\b""#, "foo", r"a\b"),
            (r#"foo="a\\b""#, "foo", r"a\\b"),
            (r#"foo="a\""#, "foo", r"a\"),
            // Cargo evaluates this like any other key-value pair.
            (r#"feature="foo""#, "feature", "foo"),
            // These can't be set as names, but can be set as keys. (rustc needs
            // raw identifiers for them, as in `--cfg r#true="foo"`.)
            (r#"true="foo""#, "true", "foo"),
            (r#"false="foo""#, "false", "foo"),
            (r#"fn="foo""#, "fn", "foo"),
        ];
        for (input, key, value) in cases {
            let pair = CfgKeyValue {
                key: key.into(),
                value: value.into(),
            };
            assert_eq!(
                CfgKeyValue::new(key, value),
                Ok(pair.clone()),
                "for {input:?}"
            );
            assert_eq!((pair.key(), pair.value()), (key, value));

            let cfg = Cfg::KeyValue(pair);
            assert_eq!(input.parse(), Ok(cfg.clone()), "for {input:?}");
            assert_eq!(cfg.to_string(), input);
        }
    }

    #[test]
    fn different_ways_to_write_a_cfg() {
        let cases = [
            (" foo ", "foo"),
            ("foo\n", "foo"),
            ("r#foo", "foo"),
            (" r#fn", "fn"),
            (r#"foo = "bar""#, r#"foo="bar""#),
            (r#"foo= "bar""#, r#"foo="bar""#),
            (r#"foo ="bar""#, r#"foo="bar""#),
            (" foo\t=\n\"bar\" ", r#"foo="bar""#),
            (r#"r#foo="bar""#, r#"foo="bar""#),
            (r#"r#true = "bar""#, r#"true="bar""#),
            // Whitespace inside the quotes is part of the value.
            (r#"foo = " bar ""#, r#"foo=" bar ""#),
        ];
        for (input, displayed) in cases {
            let cfg: Cfg = input.parse().expect("cfg is valid");
            assert_eq!(cfg.to_string(), displayed, "for {input:?}");
            assert_eq!(displayed.parse(), Ok(cfg), "for {input:?}");
        }
    }

    #[test]
    fn invalid_cfgs() {
        let cases = [
            // These are predicates on their own.
            ("unix", CfgErrorKind::Builtin),
            ("windows", CfgErrorKind::Builtin),
            ("test", CfgErrorKind::Builtin),
            ("debug_assertions", CfgErrorKind::Builtin),
            ("proc_macro", CfgErrorKind::Builtin),
            // Cargo accepts these without a value, but cfg-expr doesn't.
            ("feature", CfgErrorKind::Unsupported),
            ("panic", CfgErrorKind::Unsupported),
            ("target_os", CfgErrorKind::Unsupported),
            ("target_foo", CfgErrorKind::Unsupported),
            // These need arguments.
            ("all", CfgErrorKind::Unsupported),
            ("any", CfgErrorKind::Unsupported),
            ("not", CfgErrorKind::Unsupported),
            // These are constants.
            ("true", CfgErrorKind::Builtin),
            ("false", CfgErrorKind::Builtin),
            // These keys are determined by the platform.
            (r#"target_os="linux""#, CfgErrorKind::Builtin),
            (r#"target_os="foo""#, CfgErrorKind::Builtin),
            (r#"target_endian="little""#, CfgErrorKind::Builtin),
            (r#"target_pointer_width="64""#, CfgErrorKind::Builtin),
            (r#"target_feature="avx2""#, CfgErrorKind::Builtin),
            (r#"panic="abort""#, CfgErrorKind::Builtin),
            // Cargo accepts these, but cfg-expr doesn't.
            (r#"target_foo="bar""#, CfgErrorKind::Unsupported),
            (r#"unix="foo""#, CfgErrorKind::Unsupported),
            (r#"test="foo""#, CfgErrorKind::Unsupported),
            (r#"all="foo""#, CfgErrorKind::Unsupported),
            // rustc can't set these, even as raw identifiers.
            ("_", CfgErrorKind::Keyword),
            ("crate", CfgErrorKind::Keyword),
            ("self", CfgErrorKind::Keyword),
            ("Self", CfgErrorKind::Keyword),
            ("super", CfgErrorKind::Keyword),
            (r#"_="foo""#, CfgErrorKind::Keyword),
            (r#"crate="foo""#, CfgErrorKind::Keyword),
            (r#"self="foo""#, CfgErrorKind::Keyword),
            (r#"Self="foo""#, CfgErrorKind::Keyword),
            (r#"super="foo""#, CfgErrorKind::Keyword),
            ("", CfgErrorKind::InvalidName),
            (" ", CfgErrorKind::InvalidName),
            ("foo bar", CfgErrorKind::InvalidName),
            ("foo,", CfgErrorKind::InvalidName),
            ("foo)", CfgErrorKind::InvalidName),
            ("test-flag", CfgErrorKind::InvalidName),
            ("2foo", CfgErrorKind::InvalidName),
            ("\u{e9}", CfgErrorKind::InvalidName),
            ("\"foo\"", CfgErrorKind::InvalidName),
            ("--cfg foo", CfgErrorKind::InvalidName),
            ("cfg(foo)", CfgErrorKind::InvalidName),
            ("not(foo)", CfgErrorKind::InvalidName),
            (r#"="bar""#, CfgErrorKind::InvalidName),
            (r#"test-flag="bar""#, CfgErrorKind::InvalidName),
            (r#"--cfg foo="bar""#, CfgErrorKind::InvalidName),
            (r#"not(foo="bar")"#, CfgErrorKind::InvalidQuoting),
            ("r# foo", CfgErrorKind::InvalidName),
            ("r#r#foo", CfgErrorKind::InvalidName),
            // The part after `r#` is checked in the same way.
            ("r#self", CfgErrorKind::Keyword),
            ("r#unix", CfgErrorKind::Builtin),
            (" unix ", CfgErrorKind::Builtin),
            (r#"target_os = "linux""#, CfgErrorKind::Builtin),
            // rustc accepts raw strings, but we don't.
            (r#"foo=r"bar""#, CfgErrorKind::InvalidQuoting),
            ("foo=", CfgErrorKind::InvalidQuoting),
            ("foo=bar", CfgErrorKind::InvalidQuoting),
            ("foo='bar'", CfgErrorKind::InvalidQuoting),
            ("foo=\"", CfgErrorKind::InvalidQuoting),
            (r#"foo="bar"#, CfgErrorKind::InvalidQuoting),
            (r#"foo="bar","#, CfgErrorKind::InvalidQuoting),
            // rustc accepts this, but no expression can match it.
            (r#"foo="a\"b""#, CfgErrorKind::InvalidValue),
            (r#"foo="a", bar="b""#, CfgErrorKind::InvalidValue),
            ("foo=\"a\nb\"", CfgErrorKind::InvalidValue),
        ];
        for (input, kind) in cases {
            assert_eq!(
                input.parse::<Cfg>(),
                Err(CfgError::new(input, kind)),
                "for {input:?}",
            );
        }
    }

    #[test]
    fn constructors_reject_invalid_cfgs() {
        assert_eq!(
            CfgName::new(r#"foo="bar""#),
            Err(CfgError::new(r#"foo="bar""#, CfgErrorKind::InvalidName)),
        );
        let cases = [
            ("target_os", "linux", CfgErrorKind::Builtin),
            ("self", "bar", CfgErrorKind::Keyword),
            // Only parsing removes whitespace and `r#`.
            ("foo ", "bar", CfgErrorKind::InvalidName),
            ("r#foo", "bar", CfgErrorKind::InvalidName),
            ("foo", "\"bar\"", CfgErrorKind::InvalidValue),
        ];
        for (key, value, kind) in cases {
            assert_eq!(
                CfgKeyValue::new(key, value),
                Err(CfgError::new(format!("{key}=\"{value}\""), kind)),
                "for key {key:?} and value {value:?}",
            );
        }
    }

    #[test]
    fn error_messages() {
        let cases = [
            (
                "unix",
                "invalid cfg `unix`: this name has a built-in meaning in cfg() expressions",
            ),
            (
                "all",
                "invalid cfg `all`: target-spec can't parse cfg() expressions that check for \
                 this cfg",
            ),
            (
                "self",
                "invalid cfg `self`: rustc doesn't allow this keyword as a cfg name",
            ),
            (
                "test-flag",
                "invalid cfg `test-flag`: a name must be made up of ASCII letters, \
                 digits and underscores, and must not start with a digit",
            ),
            (
                "foo = bar",
                "invalid cfg `foo = bar`: a value must be in double quotes, as in `foo=\"bar\"`",
            ),
            (
                r#"foo="a"b""#,
                "invalid cfg `foo=\"a\"b\"`: a value can't contain a double quote or a \
                 newline",
            ),
        ];
        for (input, message) in cases {
            let error = input.parse::<Cfg>().expect_err("cfg is invalid");
            assert_eq!(error.to_string(), message);
        }
    }
}

#[cfg(all(test, feature = "proptest1"))]
mod proptests {
    use super::*;
    use crate::{Platform, TargetFeatures, TargetSpecExpression};
    use proptest::{prelude::*, sample::select};

    /// Names that rustc can't set, although cfg-expr accepts them.
    const KEYWORDS: [&str; 5] = ["_", "crate", "self", "Self", "super"];

    fn identifier_strategy() -> impl Strategy<Value = String> {
        let special = select(vec![
            "all",
            "any",
            "debug_assertions",
            "false",
            "feature",
            "not",
            "panic",
            "proc_macro",
            "test",
            "true",
            "unix",
            "windows",
        ]);
        prop_oneof![
            6 => "[a-zA-Z_][a-zA-Z0-9_]{0,8}",
            2 => "target_[a-z_]{0,8}",
            4 => special.prop_map(|name| name.to_owned()),
            1 => select(KEYWORDS.to_vec()).prop_map(|name| name.to_owned()),
        ]
    }

    /// Generates names and key-value pairs, both of those with extra syntax
    /// around them, and arbitrary strings.
    fn input_strategy() -> impl Strategy<Value = String> {
        let value = prop_oneof![
            Just("linux".to_owned()),
            "[a-z ,()=\\\\\"\n\u{e9}]{0,6}",
            any::<String>(),
        ];
        let cfg = prop_oneof![
            identifier_strategy(),
            (identifier_strategy(), value).prop_map(|(key, value)| format!("{key}=\"{value}\"")),
        ]
        .boxed();
        let affixes = select(vec![
            ("", " "),
            (" ", ""),
            ("", ","),
            ("", ",foo"),
            ("", ")"),
            ("(", ")"),
            ("any(", ")"),
            ("cfg(", ")"),
            ("not(", ")"),
            ("\"", "\""),
            ("", "=bar"),
            ("", " = \"bar\""),
            ("", "\t=\n\"bar\" "),
            ("", "-flag"),
            ("2", ""),
            ("r#", ""),
            ("", "\u{e9}"),
        ]);
        let with_syntax = (cfg.clone(), affixes)
            .prop_map(|(cfg, (prefix, suffix))| prefix.to_owned() + &cfg + suffix);
        prop_oneof![
            3 => cfg,
            2 => with_syntax,
            1 => any::<String>(),
        ]
    }

    /// Returns true if `input` is one custom cfg that rustc and Cargo can set,
    /// and that a `cfg()` expression can check for.
    fn can_have_an_effect(input: &str) -> bool {
        // cfg-expr can't parse raw identifiers.
        let input = input.trim_ascii();
        let input = input.strip_prefix("r#").unwrap_or(input);
        let Ok(expression) = Expression::parse(&format!("cfg({input})")) else {
            return false;
        };
        let predicates: Vec<_> = expression.predicates().collect();
        let (name, value) = match predicates.as_slice() {
            [Predicate::Flag(name)] => (*name, None),
            [Predicate::KeyValue { key, val }] => (*key, Some(*val)),
            [Predicate::Feature(feature)] => ("feature", Some(*feature)),
            _ => return false,
        };
        // Expressions like `not(foo)` also have a single predicate.
        let is_whole_input = match (value, input.split_once('=')) {
            (None, None) => input == name,
            (Some(value), Some((key, quoted_value))) => {
                key.trim_ascii_end() == name && quoted_value.trim_ascii() == format!("\"{value}\"")
            }
            (None, Some(_)) | (Some(_), None) => false,
        };
        // `true` and `false` are constants if they don't have a value.
        is_whole_input
            && !["true", "false"].contains(&input)
            && !KEYWORDS.contains(&name)
            && !value.is_some_and(|value| value.contains('\n'))
    }

    proptest! {
        #[test]
        fn valid_exactly_when_setting_cfg_can_have_an_effect(input in input_strategy()) {
            let parsed = input.parse::<Cfg>();
            prop_assert_eq!(parsed.is_ok(), can_have_an_effect(&input));

            if let Ok(cfg) = parsed {
                prop_assert_eq!(cfg.to_string().parse::<Cfg>(), Ok(cfg.clone()));

                let expression = TargetSpecExpression::new(&format!("cfg({cfg})"))
                    .expect("a valid cfg can be written in an expression");
                let mut platform =
                    Platform::new("x86_64-unknown-linux-gnu", TargetFeatures::Unknown)
                        .expect("platform is known");
                prop_assert_eq!(expression.eval(&platform), Some(false), "before setting it");
                platform.add_cfgs([cfg]);
                prop_assert_eq!(expression.eval(&platform), Some(true), "after setting it");
            }
        }
    }
}
