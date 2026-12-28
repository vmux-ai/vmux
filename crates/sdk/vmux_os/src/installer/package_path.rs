use std::error::Error;
use std::fmt;
use std::path::{Component, Path, PathBuf};
use std::str::FromStr;

use serde::de;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PackagePathError {
    InvalidPackageName(String),
    InvalidPackagePath(String),
    InvalidSha256Digest,
}

impl fmt::Display for PackagePathError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPackageName(value) => write!(formatter, "invalid package name: {value}"),
            Self::InvalidPackagePath(value) => write!(formatter, "invalid package path: {value}"),
            Self::InvalidSha256Digest => formatter.write_str("invalid SHA-256 digest"),
        }
    }
}

impl Error for PackagePathError {}

#[derive(Clone, Copy)]
struct ValidPackageComponent(bool);

impl From<&str> for ValidPackageComponent {
    fn from(value: &str) -> Self {
        if value.is_empty()
            || value == "."
            || value == ".."
            || value.ends_with(['.', ' '])
            || value.chars().any(|character| {
                character.is_control()
                    || matches!(
                        character,
                        '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'
                    )
            })
        {
            return Self(false);
        }
        let stem = value
            .split('.')
            .next()
            .unwrap_or_default()
            .to_ascii_uppercase();
        Self(!matches!(
            stem.as_str(),
            "CON"
                | "PRN"
                | "AUX"
                | "NUL"
                | "COM1"
                | "COM2"
                | "COM3"
                | "COM4"
                | "COM5"
                | "COM6"
                | "COM7"
                | "COM8"
                | "COM9"
                | "LPT1"
                | "LPT2"
                | "LPT3"
                | "LPT4"
                | "LPT5"
                | "LPT6"
                | "LPT7"
                | "LPT8"
                | "LPT9"
        ))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PackageName(String);

impl TryFrom<&str> for PackageName {
    type Error = PackagePathError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        if !ValidPackageComponent::from(value).0 {
            return Err(PackagePathError::InvalidPackageName(value.to_string()));
        }
        Ok(Self(value.to_string()))
    }
}

impl FromStr for PackageName {
    type Err = PackagePathError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::try_from(value)
    }
}

impl AsRef<str> for PackageName {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for PackageName {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl Serialize for PackageName {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for PackageName {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = <String as Deserialize>::deserialize(deserializer)?;
        Self::try_from(value.as_str()).map_err(de::Error::custom)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PackagePath(PathBuf);

impl TryFrom<&str> for PackagePath {
    type Error = PackagePathError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let path = Path::new(value);
        if value.is_empty() || value.contains('\\') || path.is_absolute() {
            return Err(PackagePathError::InvalidPackagePath(value.to_string()));
        }
        let mut count = 0usize;
        for component in path.components() {
            let Component::Normal(component) = component else {
                return Err(PackagePathError::InvalidPackagePath(value.to_string()));
            };
            let Some(component) = component.to_str() else {
                return Err(PackagePathError::InvalidPackagePath(value.to_string()));
            };
            if !ValidPackageComponent::from(component).0 {
                return Err(PackagePathError::InvalidPackagePath(value.to_string()));
            }
            count += 1;
        }
        if count == 0 {
            return Err(PackagePathError::InvalidPackagePath(value.to_string()));
        }
        Ok(Self(path.to_path_buf()))
    }
}

impl FromStr for PackagePath {
    type Err = PackagePathError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::try_from(value)
    }
}

impl AsRef<Path> for PackagePath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<str> for PackagePath {
    fn as_ref(&self) -> &str {
        self.0.to_str().unwrap_or_default()
    }
}

impl fmt::Display for PackagePath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.display().fmt(formatter)
    }
}

impl Serialize for PackagePath {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(self.as_ref())
    }
}

impl<'de> Deserialize<'de> for PackagePath {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = <String as Deserialize>::deserialize(deserializer)?;
        Self::try_from(value.as_str()).map_err(de::Error::custom)
    }
}

impl From<&PackageName> for PackagePath {
    fn from(name: &PackageName) -> Self {
        Self(PathBuf::from(name.as_ref()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Sha256Digest(String);

impl TryFrom<&str> for Sha256Digest {
    type Error = PackagePathError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let value = value.strip_prefix("sha256:").unwrap_or(value);
        if value.len() != 64 || !value.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(PackagePathError::InvalidSha256Digest);
        }
        Ok(Self(value.to_ascii_lowercase()))
    }
}

impl FromStr for Sha256Digest {
    type Err = PackagePathError;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::try_from(value)
    }
}

impl AsRef<str> for Sha256Digest {
    fn as_ref(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for Sha256Digest {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl<'de> Deserialize<'de> for Sha256Digest {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let value = <String as Deserialize>::deserialize(deserializer)?;
        Self::try_from(value.as_str()).map_err(de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_reject_path_syntax() {
        for value in [
            "",
            ".",
            "..",
            "a/b",
            "a\\b",
            "a:b",
            "name.",
            "name ",
            "CON",
            "com1.exe",
            "line\nbreak",
        ] {
            assert!(PackageName::try_from(value).is_err(), "{value}");
        }
        assert_eq!(
            PackageName::try_from("rust-analyzer").unwrap().as_ref(),
            "rust-analyzer"
        );
    }

    #[test]
    fn package_paths_are_relative_and_normal() {
        for value in [
            "",
            "/bin/server",
            "../server",
            "bin/../server",
            "bin\\server",
            "bin/server.",
            "bin/NUL",
        ] {
            assert!(PackagePath::try_from(value).is_err(), "{value}");
        }
        let parsed = PackagePath::try_from("node_modules/.bin/server").unwrap();
        let path: &Path = parsed.as_ref();
        assert_eq!(path, Path::new("node_modules/.bin/server"));
    }

    #[test]
    fn package_name_is_a_valid_package_path() {
        let name = PackageName::try_from("rust-analyzer").unwrap();
        let path = PackagePath::from(&name);
        let as_path: &Path = path.as_ref();
        assert_eq!(as_path, Path::new("rust-analyzer"));
    }

    #[test]
    fn serde_revalidates_names_and_paths() {
        assert!(serde_json::from_str::<PackageName>(r#""../escape""#).is_err());
        assert!(serde_json::from_str::<PackagePath>(r#""bin/../../escape""#).is_err());
        let name = serde_json::from_str::<PackageName>(r#""rust-analyzer""#).unwrap();
        let path = serde_json::from_str::<PackagePath>(r#""node_modules/.bin/server""#).unwrap();
        assert_eq!(name.as_ref(), "rust-analyzer");
        let path_str: &str = path.as_ref();
        assert_eq!(path_str, "node_modules/.bin/server");
    }

    #[test]
    fn digest_requires_sha256_hex() {
        let value = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
        assert_eq!(Sha256Digest::try_from(value).unwrap().as_ref(), value);
        assert_eq!(
            Sha256Digest::try_from(format!("sha256:{value}").as_str())
                .unwrap()
                .as_ref(),
            value
        );
        assert!(Sha256Digest::try_from("sha256:nope").is_err());
    }
}
