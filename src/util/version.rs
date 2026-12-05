/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! Small version-string comparison helpers shared by release and
//! provider compatibility code.

use std::cmp::Ordering;

/// `X.Y.Z[-suffix]`: the numeric triple first, then a prerelease sorts
/// before its release (`0.6.0-dev` < `0.6.0`). Dot-separated prerelease
/// components compare numerically when both are numeric; numeric components
/// sort before alphanumeric components, matching semver precedence for our tags.
pub(crate) fn cmp_version(a: &str, b: &str) -> Ordering {
    fn split(v: &str) -> ([u64; 3], Option<&str>) {
        let v = v.strip_prefix('v').unwrap_or(v);
        let (core, pre) = match v.split_once('-') {
            Some((c, p)) => (c, Some(p)),
            None => (v, None),
        };
        let mut numbers = [0u64; 3];
        for (n, part) in core.split('.').take(3).enumerate() {
            numbers[n] = part.parse().unwrap_or(0);
        }
        (numbers, pre)
    }
    fn cmp_prerelease(a: Option<&str>, b: Option<&str>) -> Ordering {
        match (a, b) {
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (None, None) => Ordering::Equal,
            (Some(a), Some(b)) => {
                let mut a_parts = a.split('.');
                let mut b_parts = b.split('.');
                loop {
                    match (a_parts.next(), b_parts.next()) {
                        (None, None) => break Ordering::Equal,
                        (None, Some(_)) => break Ordering::Less,
                        (Some(_), None) => break Ordering::Greater,
                        (Some(a_part), Some(b_part)) => {
                            let ordering = match (a_part.parse::<u64>(), b_part.parse::<u64>()) {
                                (Ok(a_number), Ok(b_number)) => a_number.cmp(&b_number),
                                (Ok(_), Err(_)) => Ordering::Less,
                                (Err(_), Ok(_)) => Ordering::Greater,
                                (Err(_), Err(_)) => a_part.cmp(b_part),
                            };
                            if ordering != Ordering::Equal {
                                break ordering;
                            }
                        }
                    }
                }
            }
        }
    }
    let (an, ap) = split(a);
    let (bn, bp) = split(b);
    an.cmp(&bn).then_with(|| cmp_prerelease(ap, bp))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_ordering() {
        assert_eq!(cmp_version("0.5.0", "0.5.0"), Ordering::Equal);
        assert_eq!(cmp_version("0.5.0", "v0.5.0"), Ordering::Equal);
        assert_eq!(cmp_version("0.5.0", "0.6.0"), Ordering::Less);
        assert_eq!(cmp_version("0.6.0-dev", "0.5.0"), Ordering::Greater);
        assert_eq!(cmp_version("0.6.0-dev", "0.6.0"), Ordering::Less);
        assert_eq!(cmp_version("0.6.0-rc.1", "0.6.0"), Ordering::Less);
        assert_eq!(cmp_version("0.6.0-dev", "0.6.0-rc.1"), Ordering::Less);
        assert_eq!(cmp_version("0.6.0-rc.1", "0.6.0-rc.2"), Ordering::Less);
        assert_eq!(cmp_version("0.6.0-rc.2", "0.6.0-rc.10"), Ordering::Less);
    }
}
