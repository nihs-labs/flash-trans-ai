use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use thiserror::Error;

/// A version string that is not valid semver 2.0.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("invalid semver version {input:?}: {reason}")]
pub struct VersionError {
    pub input: String,
    pub reason: String,
}

/// A semantic version (semver 2.0).
///
/// Ordering and equality follow semver *precedence*: pre-releases sort before
/// the release (`0.3.0-beta.1 < 0.3.0`) and build metadata (`+build`) is ignored.
#[derive(Debug, Clone)]
pub struct Version(semver::Version);

impl Version {
    /// Parses a strict semver string (`MAJOR.MINOR.PATCH[-pre][+build]`, no `v` prefix).
    pub fn parse(input: &str) -> Result<Self, VersionError> {
        semver::Version::parse(input)
            .map(Self)
            .map_err(|e| VersionError {
                input: input.to_owned(),
                reason: e.to_string(),
            })
    }

    /// A release version without pre-release or build metadata.
    pub const fn new(major: u64, minor: u64, patch: u64) -> Self {
        Self(semver::Version::new(major, minor, patch))
    }

    /// `0.0.0` — the "nobody is blocked" minimum.
    pub const fn zero() -> Self {
        Self::new(0, 0, 0)
    }

    pub fn major(&self) -> u64 {
        self.0.major
    }

    pub fn minor(&self) -> u64 {
        self.0.minor
    }

    pub fn patch(&self) -> u64 {
        self.0.patch
    }

    pub fn is_prerelease(&self) -> bool {
        !self.0.pre.is_empty()
    }
}

/// Compares two versions by semver precedence (`0.3.0-beta.1 < 0.3.0`).
pub fn compare(a: &Version, b: &Version) -> Ordering {
    a.0.cmp_precedence(&b.0)
}

/// Parses then compares two version strings by semver precedence.
pub fn compare_str(a: &str, b: &str) -> Result<Ordering, VersionError> {
    Ok(compare(&Version::parse(a)?, &Version::parse(b)?))
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> Ordering {
        compare(self, other)
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl PartialEq for Version {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other) == Ordering::Equal
    }
}

impl Eq for Version {}

impl Hash for Version {
    // Must agree with `Eq`: build metadata is not part of the identity.
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.0.major.hash(state);
        self.0.minor.hash(state);
        self.0.patch.hash(state);
        self.0.pre.hash(state);
    }
}

impl fmt::Display for Version {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

impl FromStr for Version {
    type Err = VersionError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl Serialize for Version {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Version {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Version::parse(&s).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(s: &str) -> Version {
        match Version::parse(s) {
            Ok(v) => v,
            Err(e) => panic!("{e}"),
        }
    }

    #[test]
    fn ac_012_12_compare_orders_prerelease_before_release() {
        assert_eq!(compare(&v("0.3.0-beta.1"), &v("0.3.0")), Ordering::Less);
        assert_eq!(compare(&v("0.3.0"), &v("0.3.0-beta.1")), Ordering::Greater);
        assert!(v("0.3.0-beta.1") < v("0.3.0"));
    }

    #[test]
    fn ac_012_12_compare_follows_semver_precedence() {
        // Ordered list from the semver 2.0 spec §11, plus numeric (not lexical) parts.
        let ordered = [
            "0.9.0",
            "0.10.0",
            "1.0.0-alpha",
            "1.0.0-alpha.1",
            "1.0.0-alpha.beta",
            "1.0.0-beta",
            "1.0.0-beta.2",
            "1.0.0-beta.11",
            "1.0.0-rc.1",
            "1.0.0",
            "1.0.1",
            "1.2.0",
            "2.0.0",
        ];
        for pair in ordered.windows(2) {
            assert_eq!(
                compare_str(pair[0], pair[1]),
                Ok(Ordering::Less),
                "{} < {}",
                pair[0],
                pair[1]
            );
        }
        assert_eq!(compare_str("1.2.3", "1.2.3"), Ok(Ordering::Equal));
    }

    #[test]
    fn ac_012_12_build_metadata_is_ignored() {
        assert_eq!(compare(&v("1.0.0+abc"), &v("1.0.0+xyz")), Ordering::Equal);
        assert_eq!(v("1.0.0+abc"), v("1.0.0"));
    }

    #[test]
    fn ac_012_12_rejects_non_semver() {
        for bad in [
            "", "1", "1.2", "v1.2.3", "1.2.3.4", "01.2.3", "abc", " 1.2.3",
        ] {
            assert!(Version::parse(bad).is_err(), "{bad:?} should be rejected");
        }
        assert!(compare_str("1.0.0", "nope").is_err());
    }

    #[test]
    fn ac_012_12_version_serializes_as_string() {
        let json = serde_json::to_string(&v("0.3.0-beta.1")).unwrap_or_default();
        assert_eq!(json, "\"0.3.0-beta.1\"");
        let back: Result<Version, _> = serde_json::from_str("\"0.3.1\"");
        assert_eq!(back.ok(), Some(v("0.3.1")));
        let bad: Result<Version, _> = serde_json::from_str("\"0.3\"");
        assert!(bad.is_err());
    }
}
