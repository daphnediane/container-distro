/*
 * Copyright (c) 2026 Daphne Pfister
 * SPDX-License-Identifier: BSD-2-Clause
 * See LICENSE file for full license text
 */

//! Small version-string comparison helpers shared by release and
//! provider compatibility code.

use std::cmp::Ordering;

/// `X.Y.Z[-suffix]`: the numeric triple first, then a prerelease sorts
/// before its release (`0.6.0-dev` < `0.6.0`). Two prerelease suffixes
/// compare lexically — `dev` < `rc.N` — close enough for our tags.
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
    let (an, ap) = split(a);
    let (bn, bp) = split(b);
    an.cmp(&bn).then_with(|| match (ap, bp) {
        (None, Some(_)) => Ordering::Greater,
        (Some(_), None) => Ordering::Less,
        (x, y) => x.cmp(&y),
    })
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
    }
}
