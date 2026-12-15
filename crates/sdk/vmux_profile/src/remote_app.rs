use std::path::PathBuf;

use crate::Product;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteAppPaths {
    root: PathBuf,
}

impl RemoteAppPaths {
    pub fn current() -> Option<Self> {
        #[cfg(any(target_os = "macos", target_os = "ios"))]
        let base = PathBuf::from(std::env::var_os("HOME")?).join("Library/Application Support");
        #[cfg(not(any(target_os = "macos", target_os = "ios")))]
        let base = std::env::var_os("XDG_DATA_HOME")
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share"))
            })?;
        Some(Self {
            root: base.join(Product::remote_data_name()),
        })
    }

    pub fn at(root: PathBuf) -> Self {
        Self { root }
    }

    pub fn data_dir(&self) -> PathBuf {
        self.root.clone()
    }

    pub fn log_dir(&self) -> PathBuf {
        self.root.join("logs")
    }

    pub fn pairing_file(&self) -> PathBuf {
        self.root.join("pairing.ron")
    }

    pub fn legacy_pairing_file(&self) -> PathBuf {
        self.root.join("pairing.json")
    }

    pub fn panic_log(&self) -> PathBuf {
        self.log_dir().join("vmux-mobile-panic.log")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_app_paths_nest_under_data_dir() {
        let paths = RemoteAppPaths::at(PathBuf::from("/tmp/Vmux Remote"));
        assert_eq!(paths.data_dir(), PathBuf::from("/tmp/Vmux Remote"));
        assert_eq!(paths.log_dir(), PathBuf::from("/tmp/Vmux Remote/logs"));
        assert_eq!(
            paths.pairing_file(),
            PathBuf::from("/tmp/Vmux Remote/pairing.ron")
        );
        assert_eq!(
            paths.legacy_pairing_file(),
            PathBuf::from("/tmp/Vmux Remote/pairing.json")
        );
        assert_eq!(
            paths.panic_log(),
            PathBuf::from("/tmp/Vmux Remote/logs/vmux-mobile-panic.log")
        );
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    #[test]
    fn current_uses_product_remote_data_name_under_application_support() {
        if let Some(paths) = RemoteAppPaths::current() {
            assert!(paths.data_dir().ends_with(
                PathBuf::from("Library/Application Support").join(Product::remote_data_name())
            ));
        }
    }
}
