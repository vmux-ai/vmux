use std::path::{Path, PathBuf};

use crate::Product;

#[derive(Clone, Copy)]
struct AbsoluteXdgPath<'a>(Option<&'a str>);

impl From<AbsoluteXdgPath<'_>> for Option<PathBuf> {
    fn from(raw: AbsoluteXdgPath<'_>) -> Self {
        raw.0
            .map(str::trim)
            .filter(|value| value.starts_with('/'))
            .map(PathBuf::from)
    }
}

#[derive(Clone, Copy)]
pub(crate) struct LinuxHomeDir<'a>(pub(crate) Option<&'a str>);

impl From<LinuxHomeDir<'_>> for PathBuf {
    fn from(home: LinuxHomeDir<'_>) -> Self {
        home.0
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(Self::from)
            .unwrap_or_else(|| Self::from("/"))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct LinuxDataBase<'a>(pub(crate) Option<&'a str>, pub(crate) &'a Path);

impl From<LinuxDataBase<'_>> for PathBuf {
    fn from(input: LinuxDataBase<'_>) -> Self {
        Option::<Self>::from(AbsoluteXdgPath(input.0))
            .unwrap_or_else(|| input.1.join(".local").join("share"))
    }
}

#[derive(Clone, Copy)]
pub(crate) struct LinuxRemoteAppDataBase<'a>(
    pub(crate) Option<&'a str>,
    pub(crate) Option<&'a str>,
);

impl From<LinuxRemoteAppDataBase<'_>> for Option<PathBuf> {
    fn from(input: LinuxRemoteAppDataBase<'_>) -> Self {
        if let Some(base) = Self::from(AbsoluteXdgPath(input.0)) {
            return Some(base);
        }
        input
            .1
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(|value| PathBuf::from(value).join(".local").join("share"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinuxProfileLayout {
    pub home: PathBuf,
    pub data_base: PathBuf,
    pub config_base: PathBuf,
    pub runtime_base: Option<PathBuf>,
    pub app_dir_name: String,
    pub remote_data_name: String,
}

impl From<(Option<&str>, Option<&str>, Option<&str>, Option<&str>)> for LinuxProfileLayout {
    fn from(
        (home, xdg_data_home, xdg_config_home, xdg_runtime_dir): (
            Option<&str>,
            Option<&str>,
            Option<&str>,
            Option<&str>,
        ),
    ) -> Self {
        let resolved_home = PathBuf::from(LinuxHomeDir(home));
        let data_base = Option::<PathBuf>::from(LinuxRemoteAppDataBase(xdg_data_home, home))
            .unwrap_or_else(|| {
                PathBuf::from(LinuxDataBase(xdg_data_home, resolved_home.as_path()))
            });
        let config_base = Option::<PathBuf>::from(AbsoluteXdgPath(xdg_config_home))
            .unwrap_or_else(|| resolved_home.join(".config"));
        let runtime_base = Option::<PathBuf>::from(AbsoluteXdgPath(xdg_runtime_dir));
        Self {
            home: resolved_home,
            data_base,
            config_base,
            runtime_base,
            app_dir_name: Product::runtime_stem().to_string(),
            remote_data_name: Product::remote_data_name().to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Profile;

    #[test]
    fn resolves_explicit_xdg_data_config_and_runtime_directories() {
        let layout = LinuxProfileLayout::from((
            Some("/home/alice"),
            Some("/srv/alice/data"),
            Some("/srv/alice/config"),
            Some("/run/user/1000"),
        ));
        assert_eq!(layout.home, Path::new("/home/alice"));
        assert_eq!(layout.data_base, Path::new("/srv/alice/data"));
        assert_eq!(layout.config_base, Path::new("/srv/alice/config"));
        assert_eq!(
            layout.runtime_base.as_deref(),
            Some(Path::new("/run/user/1000"))
        );
        let data_dir = layout.data_base.join(&layout.app_dir_name);
        assert_eq!(
            data_dir,
            PathBuf::from("/srv/alice/data").join(Product::runtime_stem())
        );
        assert_eq!(
            layout.config_base.join(&layout.app_dir_name),
            PathBuf::from("/srv/alice/config").join(Product::runtime_stem())
        );
        assert_eq!(
            layout
                .runtime_base
                .as_ref()
                .map(|base| base.join(&layout.app_dir_name)),
            Some(PathBuf::from("/run/user/1000").join(Product::runtime_stem()))
        );
        assert_eq!(
            layout.data_base.join(&layout.remote_data_name),
            PathBuf::from("/srv/alice/data").join(Product::remote_data_name())
        );
        assert_eq!(
            data_dir
                .join("profiles")
                .join(Profile::named("Work/Team").id()),
            data_dir.join("profiles").join("work-team")
        );
        assert_eq!(
            data_dir.join("profiles").join(Profile::named("  ").id()),
            data_dir.join("profiles").join("personal")
        );
    }

    #[test]
    fn falls_back_to_home_defaults_when_xdg_vars_are_missing_empty_or_relative() {
        let layout = LinuxProfileLayout::from((
            Some("/home/bob"),
            Some("relative/data"),
            Some("   "),
            Some("relative/run"),
        ));
        assert_eq!(layout.home, Path::new("/home/bob"));
        assert_eq!(layout.data_base, Path::new("/home/bob/.local/share"));
        assert_eq!(layout.config_base, Path::new("/home/bob/.config"));
        assert_eq!(layout.runtime_base, None);
        assert_eq!(
            layout.data_base.join(&layout.app_dir_name),
            PathBuf::from("/home/bob/.local/share").join(Product::runtime_stem())
        );
        assert_eq!(
            layout.config_base.join(&layout.app_dir_name),
            PathBuf::from("/home/bob/.config").join(Product::runtime_stem())
        );

        let fallback = LinuxProfileLayout::from((None, None, None, None));
        assert_eq!(fallback.home, Path::new("/"));
        assert_eq!(fallback.data_base, Path::new("/.local/share"));
        assert_eq!(fallback.config_base, Path::new("/.config"));
        assert_eq!(fallback.runtime_base, None);
    }

    #[test]
    fn remote_app_data_base_honors_xdg_and_falls_back_to_home_or_none() {
        assert_eq!(
            Option::<PathBuf>::from(LinuxRemoteAppDataBase(
                Some("/custom/share"),
                Some("/home/alice")
            )),
            Some(PathBuf::from("/custom/share"))
        );
        assert_eq!(
            Option::<PathBuf>::from(LinuxRemoteAppDataBase(
                Some("relative/path"),
                Some("/home/alice")
            )),
            Some(PathBuf::from("/home/alice/.local/share"))
        );
        assert_eq!(
            Option::<PathBuf>::from(LinuxRemoteAppDataBase(None, None)),
            None
        );
    }
}
