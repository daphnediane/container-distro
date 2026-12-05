/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! Property tests for the `--secret NAME[=SOURCE]` parser (#48): it takes
//! user-supplied CLI strings that may *be* a pasted secret, so it must
//! never panic, accept only the documented grammar, and never echo what
//! followed `=` back in an error. Proptest writes any failing case into
//! `proptest-regressions/` — commit those files; they are the regression
//! corpus.

use std::str::FromStr;

use container_distro::distro::{SecretSource, SecretSpec};
use proptest::prelude::*;
use proptest::string::string_regex;

/// A name-ish string: mostly valid identifiers, sometimes junk.
fn name_like() -> impl Strategy<Value = String> {
    prop_oneof![
        string_regex("[A-Za-z_][A-Za-z0-9_]{0,20}").unwrap(),
        string_regex("[A-Za-z0-9_ ./=:-]{0,12}").unwrap(),
    ]
}

/// `PREFIX:REST` sources, including unknown prefixes and literal values.
fn source_like() -> impl Strategy<Value = String> {
    (
        prop::sample::select(&["env:", "file:", "keychain:", "", "ENV:", "literal:"]),
        string_regex("[A-Za-z0-9_ /.:=-]{0,16}").unwrap(),
    )
        .prop_map(|(p, rest)| format!("{p}{rest}"))
}

proptest! {
    #[test]
    fn secret_spec_never_panics(s in "\\PC{0,40}") {
        let _ = SecretSpec::from_str(&s);
    }

    #[test]
    fn secret_spec_grammar(name in name_like(), source in source_like()) {
        let arg = format!("{name}={source}");
        match SecretSpec::from_str(&arg) {
            Ok(spec) => {
                // Accepted names are identifiers; sources keep their payload.
                prop_assert!(spec.name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
                prop_assert_eq!(&spec.name, &name);
                match spec.source {
                    SecretSource::Env(v) => prop_assert_eq!(format!("env:{v}"), source),
                    SecretSource::File(p) => {
                        prop_assert_eq!(format!("file:{}", p.display()), source);
                    }
                    SecretSource::Keychain(k) => prop_assert_eq!(format!("keychain:{k}"), source),
                }
            }
            Err(e) => {
                // A source that isn't a known prefix may be a literal
                // secret: it must not appear in the message.
                let known = ["env:", "file:", "keychain:"].iter().any(|p| source.starts_with(p));
                if !known && source.len() >= 4 {
                    let msg = format!("{e:#}");
                    prop_assert!(!msg.contains(&source), "{msg}");
                }
            }
        }
    }
}
