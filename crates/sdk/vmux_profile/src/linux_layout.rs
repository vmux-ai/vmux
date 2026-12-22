use std::path::{Path, PathBuf};

use crate::{Product, Profile};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinuxProfileLayout {
    home: PathBuf,
    data_base: PathBuf,
    config_base: PathBuf,
    runtime_base: Option<PathBuf>,
    app_dir_name: String,
    remote_data_name: String,
}

impl LinuxProfileLayout {
    pub fn resolve(
        home: Option<&str>,
        xdg_data_home: Option<&str>,
        xdg_config_home: Option<&str>,
        xdg_runtime_dir: Option<&str>,
    ) -> Self {
        let resolved_home = Self::home_for(home);
        let data_base = Self::data_base_for(xdg_data_home, &resolved_home);
        let config_base = Self::config_base_for(xdg_config_home, &resolved_home);
        let runtime_base = Self::runtime_base_for(xdg_runtime_dir);
        Self {
            home: resolved_home,
            data_base,
            config_base,
            runtime_base,
            app_dir_name: Product::runtime_stem().to_string(),
            remote_data_name: Product::remote_data_name().to_string(),
        }
    }

    pub fn home_for(home: Option<&str>) -> PathBuf {
        home.map(str::trim)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("/"))
    }

    pub fn data_base_for(xdg_data_home: Option<&str>, home: &Path) -> PathBuf {
        Self::absolute_xdg_path(xdg_data_home).unwrap_or_else(|| home.join(".local").join("share"))
    }

    pub fn config_base_for(xdg_config_home: Option<&str>, home: &Path) -> PathBuf {
        Self::absolute_xdg_path(xdg_config_home).unwrap_or_else(|| home.join(".config"))
    }

    pub fn runtime_base_for(xdg_runtime_dir: Option<&str>) -> Option<PathBuf> {
        Self::absolute_xdg_path(xdg_runtime_dir)
    }

    pub fn remote_app_data_base_for(
        xdg_data_home: Option<&str>,
        home: Option<&str>,
    ) -> Option<PathBuf> {
        if let Some(base) = Self::absolute_xdg_path(xdg_data_home) {
            return Some(base);
        }
        home.map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| PathBuf::from(value).join(".local").join("share"))
    }

    pub fn home_dir(&self) -> &Path {
        &self.home
    }

    pub fn data_base(&self) -> &Path {
        &self.data_base
    }

    pub fn config_base(&self) -> &Path {
        &self.config_base
    }

    pub fn runtime_base(&self) -> Option<&Path> {
        self.runtime_base.as_deref()
    }

    pub fn data_dir(&self) -> PathBuf {
        self.data_base.join(&self.app_dir_name)
    }

    pub fn config_dir(&self) -> PathBuf {
        self.config_base.join(&self.app_dir_name)
    }

    pub fn runtime_dir(&self) -> Option<PathBuf> {
        self.runtime_base
            .as_ref()
            .map(|base| base.join(&self.app_dir_name))
    }

    pub fn remote_app_data_dir(&self) -> PathBuf {
        self.data_base.join(&self.remote_data_name)
    }

    pub fn profile_dir(&self, profile: &Profile) -> PathBuf {
        self.data_dir().join("profiles").join(profile.id())
    }

    fn absolute_xdg_path(raw: Option<&str>) -> Option<PathBuf> {
        raw.map(str::trim)
            .filter(|value| value.starts_with('/'))
            .map(PathBuf::from)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_explicit_xdg_data_config_and_runtime_directories() {
        let layout = LinuxProfileLayout::resolve(
            Some("/home/alice"),
            Some("/srv/alice/data"),
            Some("/srv/alice/config"),
            Some("/run/user/1000"),
        );
        assert_eq!(layout.home_dir(), Path::new("/home/alice"));
        assert_eq!(layout.data_base(), Path::new("/srv/alice/data"));
        assert_eq!(layout.config_base(), Path::new("/srv/alice/config"));
        assert_eq!(layout.runtime_base(), Some(Path::new("/run/user/1000")));
        assert_eq!(
            layout.data_dir(),
            PathBuf::from("/srv/alice/data").join(Product::runtime_stem())
        );
        assert_eq!(
            layout.config_dir(),
            PathBuf::from("/srv/alice/config").join(Product::runtime_stem())
        );
        assert_eq!(
            layout.runtime_dir(),
            Some(PathBuf::from("/run/user/1000").join(Product::runtime_stem()))
        );
        assert_eq!(
            layout.remote_app_data_dir(),
            PathBuf::from("/srv/alice/data").join(Product::remote_data_name())
        );
        assert_eq!(
            layout.profile_dir(&Profile::named("Work/Team")),
            layout.data_dir().join("profiles").join("work-team")
        );
        assert_eq!(
            layout.profile_dir(&Profile::named("  ")),
            layout.data_dir().join("profiles").join("personal")
        );
    }

    #[test]
    fn falls_back_to_home_defaults_when_xdg_vars_are_missing_empty_or_relative() {
        let layout = LinuxProfileLayout::resolve(
            Some("/home/bob"),
            Some("relative/data"),
            Some("   "),
            Some("relative/run"),
        );
        assert_eq!(layout.home_dir(), Path::new("/home/bob"));
        assert_eq!(layout.data_base(), Path::new("/home/bob/.local/share"));
        assert_eq!(layout.config_base(), Path::new("/home/bob/.config"));
        assert_eq!(layout.runtime_base(), None);
        assert_eq!(
            layout.data_dir(),
            PathBuf::from("/home/bob/.local/share").join(Product::runtime_stem())
        );
        assert_eq!(
            layout.config_dir(),
            PathBuf::from("/home/bob/.config").join(Product::runtime_stem())
        );
        assert_eq!(layout.runtime_dir(), None);

        let fallback = LinuxProfileLayout::resolve(None, None, None, None);
        assert_eq!(fallback.home_dir(), Path::new("/"));
        assert_eq!(fallback.data_base(), Path::new("/.local/share"));
        assert_eq!(fallback.config_base(), Path::new("/.config"));
        assert_eq!(fallback.runtime_dir(), None);
    }

    #[test]
    fn remote_app_data_base_honors_xdg_and_falls_back_to_home_or_none() {
        assert_eq!(
            LinuxProfileLayout::remote_app_data_base_for(
                Some("/custom/share"),
                Some("/home/alice")
            ),
            Some(PathBuf::from("/custom/share"))
        );
        assert_eq!(
            LinuxProfileLayout::remote_app_data_base_for(
                Some("relative/path"),
                Some("/home/alice")
            ),
            Some(PathBuf::from("/home/alice/.local/share"))
        );
        assert_eq!(
            LinuxProfileLayout::remote_app_data_base_for(None, None),
            None
        );
    }
}
