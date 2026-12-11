use std::path::PathBuf;

use vmux_profile::GIT_HASH;
use vmux_profile::Product;
use vmux_profile::ServicePaths;

#[derive(Clone, Debug)]
pub struct LaunchAgent {
    profile: String,
}

impl LaunchAgent {
    pub fn current() -> Self {
        Self::for_profile(ServicePaths::build_profile())
    }

    pub fn for_profile(profile: impl Into<String>) -> Self {
        Self {
            profile: profile.into(),
        }
    }

    pub fn profile(&self) -> &str {
        &self.profile
    }

    pub fn label(&self) -> String {
        let product = Product::service_id();
        match self.profile.as_str() {
            "release" => product.into(),
            "local" => format!("{product}.{GIT_HASH}"),
            profile => format!("{product}.{profile}"),
        }
    }

    pub fn plist_path(&self) -> std::io::Result<PathBuf> {
        let home = std::env::var_os("HOME").ok_or_else(|| {
            std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "HOME environment variable is not set",
            )
        })?;
        Ok(PathBuf::from(home)
            .join("Library/LaunchAgents")
            .join(format!("{}.plist", self.label())))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launchd_label_includes_profile() {
        assert_eq!(
            LaunchAgent::for_profile("dev").label(),
            "ai.vmux.service.dev"
        );
        assert_eq!(
            LaunchAgent::for_profile("release").label(),
            "ai.vmux.service"
        );
        let local = LaunchAgent::for_profile("local").label();
        assert!(local.starts_with("ai.vmux.service."));
        assert_ne!(local, "ai.vmux.service.local");
    }

    #[test]
    fn plist_path_lives_in_user_launchagents() {
        let path = LaunchAgent::for_profile("dev").plist_path().unwrap();
        let path = path.to_string_lossy();
        assert!(path.contains("Library/LaunchAgents"));
        assert!(path.ends_with("ai.vmux.service.dev.plist"));
    }
}
