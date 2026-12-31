use std::env::consts;

use crate::package_path::{PackagePath, Sha256Digest};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Asset {
    pub target: String,
    pub file: PackagePath,
    pub bin: Option<PackagePath>,
    pub sha256: Option<Sha256Digest>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlatformTarget(pub &'static str);

impl Default for PlatformTarget {
    fn default() -> Self {
        Self(match (consts::OS, consts::ARCH) {
            ("macos", "aarch64") => "darwin_arm64",
            ("macos", "x86_64") => "darwin_x64",
            ("linux", "x86_64") => "linux_x64_gnu",
            ("linux", "aarch64") => "linux_arm64_gnu",
            ("windows", "x86_64") => "win_x64",
            ("windows", "aarch64") => "win_arm64",
            _ => "unsupported",
        })
    }
}

pub struct SelectedAsset<'a>(pub &'a Asset);

impl<'a> TryFrom<(PlatformTarget, &'a [Asset])> for SelectedAsset<'a> {
    type Error = ();

    fn try_from((target, assets): (PlatformTarget, &'a [Asset])) -> Result<Self, Self::Error> {
        if let Some(asset) = assets.iter().find(|asset| asset.target == target.0) {
            return Ok(Self(asset));
        }
        if target.0 == "linux_x64_gnu"
            && let Some(asset) = assets.iter().find(|asset| asset.target == "linux_x64_musl")
        {
            return Ok(Self(asset));
        }
        Err(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    impl Asset {
        fn sample(target: &str) -> Self {
            Self {
                target: target.into(),
                file: PackagePath::try_from(format!("file-{target}.gz").as_str()).unwrap(),
                bin: Some(PackagePath::try_from("bin").unwrap()),
                sha256: None,
            }
        }
    }

    #[test]
    fn host_target_is_known_on_this_machine() {
        assert_ne!(PlatformTarget::default().0, "unsupported");
    }

    #[test]
    fn picks_exact_target() {
        let assets = vec![
            Asset::sample("darwin_arm64"),
            Asset::sample("linux_x64_gnu"),
        ];
        assert_eq!(
            SelectedAsset::try_from((PlatformTarget("darwin_arm64"), assets.as_slice()))
                .ok()
                .unwrap()
                .0
                .target,
            "darwin_arm64"
        );
    }

    #[test]
    fn linux_x64_falls_back_to_musl() {
        let assets = vec![
            Asset::sample("linux_x64_musl"),
            Asset::sample("darwin_arm64"),
        ];
        assert_eq!(
            SelectedAsset::try_from((PlatformTarget("linux_x64_gnu"), assets.as_slice()))
                .ok()
                .unwrap()
                .0
                .target,
            "linux_x64_musl"
        );
    }

    #[test]
    fn no_match_is_none() {
        let assets = vec![Asset::sample("win_x64")];
        assert!(
            SelectedAsset::try_from((PlatformTarget("darwin_arm64"), assets.as_slice())).is_err()
        );
    }
}
