use std::path::PathBuf;

use crate::platform::CurrentRemoteApp;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteAppPaths {
    pub root: PathBuf,
}

impl From<PathBuf> for RemoteAppPaths {
    fn from(root: PathBuf) -> Self {
        Self { root }
    }
}

impl TryFrom<()> for RemoteAppPaths {
    type Error = ();

    fn try_from((): ()) -> Result<Self, Self::Error> {
        Self::try_from(CurrentRemoteApp)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    use crate::Product;

    #[test]
    fn remote_app_paths_nest_under_data_dir() {
        let paths = RemoteAppPaths::from(PathBuf::from("/tmp/Vmux Remote"));
        assert_eq!(paths.root, PathBuf::from("/tmp/Vmux Remote"));
        assert_eq!(
            paths.root.join("logs"),
            PathBuf::from("/tmp/Vmux Remote/logs")
        );
        assert_eq!(
            paths.root.join("pairing.ron"),
            PathBuf::from("/tmp/Vmux Remote/pairing.ron")
        );
        assert_eq!(
            paths.root.join("logs").join("vmux-mobile-panic.log"),
            PathBuf::from("/tmp/Vmux Remote/logs/vmux-mobile-panic.log")
        );
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    #[test]
    fn current_uses_product_remote_data_name_under_application_support() {
        if let Ok(paths) = RemoteAppPaths::try_from(()) {
            assert!(paths.root.ends_with(
                PathBuf::from("Library/Application Support").join(Product::REMOTE_DATA_NAME)
            ));
        }
    }
}
