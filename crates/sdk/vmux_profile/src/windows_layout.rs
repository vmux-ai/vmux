use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use vmux_path::{WindowsHomeEnv, WindowsPathValidator};

use crate::{Product, Profile};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsProfileLayout {
    local_app_data: PathBuf,
    home: PathBuf,
    product_data_name: String,
    product_config_name: String,
    remote_data_name: String,
}

impl WindowsProfileLayout {
    pub fn resolve(
        local_app_data: Option<&str>,
        userprofile: Option<&str>,
        homedrive: Option<&str>,
        homepath: Option<&str>,
        home: Option<&str>,
    ) -> Self {
        let resolved_home = WindowsHomeEnv {
            userprofile,
            homedrive,
            homepath,
            home,
        }
        .resolve()
        .unwrap_or_else(|| PathBuf::from(r"C:\"));
        let resolved_local = Self::data_base_for(local_app_data, &resolved_home);
        Self {
            local_app_data: resolved_local,
            home: resolved_home,
            product_data_name: Product::data_name().to_string(),
            product_config_name: Product::config_name().to_string(),
            remote_data_name: Product::remote_data_name().to_string(),
        }
    }

    pub fn data_base_for(local_app_data: Option<&str>, home: &Path) -> PathBuf {
        local_app_data
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| home.join("AppData").join("Local"))
    }

    pub fn home_dir(&self) -> &Path {
        &self.home
    }

    pub fn data_base(&self) -> &Path {
        &self.local_app_data
    }

    pub fn data_dir(&self) -> PathBuf {
        self.local_app_data.join(&self.product_data_name)
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.data_dir().join("cache")
    }

    pub fn config_dir(&self) -> PathBuf {
        self.home.join(&self.product_config_name)
    }

    pub fn remote_app_data_dir(&self) -> PathBuf {
        self.local_app_data.join(&self.remote_data_name)
    }

    pub fn profile_dir(&self, profile: &Profile) -> PathBuf {
        self.data_dir().join("profiles").join(profile.id())
    }

    pub fn dpapi_root_path(&self, safe_storage_dir: &Path) -> PathBuf {
        safe_storage_dir.join("dpapi-root.bin")
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RelocationError {
    EmptyPath,
    InvalidSourcePath,
    InvalidTargetPath,
    SamePath,
    TargetInsideSource,
    ReservedSegment(String),
}

impl fmt::Display for RelocationError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyPath => {
                formatter.write_str("relocation source and target must not be empty")
            }
            Self::InvalidSourcePath => {
                formatter.write_str("relocation source must have a parent and file name")
            }
            Self::InvalidTargetPath => {
                formatter.write_str("relocation target must have a parent and file name")
            }
            Self::SamePath => formatter.write_str("relocation source and target must differ"),
            Self::TargetInsideSource => {
                formatter.write_str("relocation target cannot reside inside source")
            }
            Self::ReservedSegment(raw) => {
                write!(
                    formatter,
                    "relocation path contains reserved segment: {raw}"
                )
            }
        }
    }
}

impl Error for RelocationError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RelocationSpec {
    pub source: PathBuf,
    pub target: PathBuf,
}

impl RelocationSpec {
    pub fn new(source: PathBuf, target: PathBuf) -> Self {
        Self { source, target }
    }

    pub fn validate(&self) -> Result<(), RelocationError> {
        if self.source.as_os_str().is_empty() || self.target.as_os_str().is_empty() {
            return Err(RelocationError::EmptyPath);
        }
        if self.source.parent().is_none() || self.source.file_name().is_none() {
            return Err(RelocationError::InvalidSourcePath);
        }
        if self.target.parent().is_none() || self.target.file_name().is_none() {
            return Err(RelocationError::InvalidTargetPath);
        }
        if self.source == self.target {
            return Err(RelocationError::SamePath);
        }
        if self.target.starts_with(&self.source) {
            return Err(RelocationError::TargetInsideSource);
        }
        for path in [&self.source, &self.target] {
            if let Some(raw) = path.to_str()
                && WindowsPathValidator::new(raw).has_reserved_component()
            {
                return Err(RelocationError::ReservedSegment(raw.to_string()));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_localappdata_data_cache_config_and_profile_layout() {
        let layout = WindowsProfileLayout::resolve(
            Some(r"C:\Users\alice\AppData\Local"),
            Some(r"C:\Users\alice"),
            None,
            None,
            None,
        );
        assert_eq!(layout.home_dir(), Path::new(r"C:\Users\alice"));
        assert_eq!(
            layout.data_base(),
            Path::new(r"C:\Users\alice\AppData\Local")
        );
        assert_eq!(
            layout.data_dir(),
            PathBuf::from(r"C:\Users\alice\AppData\Local").join(Product::data_name())
        );
        assert_eq!(
            layout.cache_dir(),
            PathBuf::from(r"C:\Users\alice\AppData\Local")
                .join(Product::data_name())
                .join("cache")
        );
        assert_eq!(
            layout.config_dir(),
            PathBuf::from(r"C:\Users\alice").join(Product::config_name())
        );
        assert_eq!(
            layout.remote_app_data_dir(),
            PathBuf::from(r"C:\Users\alice\AppData\Local").join(Product::remote_data_name())
        );
        assert_eq!(
            layout.profile_dir(&Profile::named("Work/Team")),
            layout.data_dir().join("profiles").join("work-team")
        );
        assert_eq!(
            layout.profile_dir(&Profile::named("  ")),
            layout.data_dir().join("profiles").join("personal")
        );
        assert_eq!(
            layout.dpapi_root_path(Path::new(r"C:\Users\alice\AppData\Local\Vmux\safe-storage")),
            PathBuf::from(r"C:\Users\alice\AppData\Local\Vmux\safe-storage").join("dpapi-root.bin")
        );
    }

    #[test]
    fn falls_back_to_userprofile_and_homedrive_when_localappdata_missing() {
        let from_userprofile =
            WindowsProfileLayout::resolve(None, Some(r"C:\Users\bob"), None, None, None);
        assert_eq!(
            from_userprofile.data_base(),
            PathBuf::from(r"C:\Users\bob").join("AppData").join("Local")
        );

        let from_homedrive = WindowsProfileLayout::resolve(
            Some("  "),
            None,
            Some("D:"),
            Some(r"\Users\carol"),
            None,
        );
        assert_eq!(from_homedrive.home_dir(), Path::new(r"D:\Users\carol"));
        assert_eq!(
            from_homedrive.data_base(),
            PathBuf::from(r"D:\Users\carol")
                .join("AppData")
                .join("Local")
        );
    }

    #[test]
    fn relocation_spec_validates_bounds_and_rejects_reserved_names() {
        let valid = RelocationSpec::new(
            PathBuf::from(r"C:\Users\alice\AppData\Local\Vmux\old"),
            PathBuf::from(r"C:\Users\alice\AppData\Local\Vmux\new"),
        );
        assert!(valid.validate().is_ok());

        let identical = RelocationSpec::new(PathBuf::from("/tmp/same"), PathBuf::from("/tmp/same"));
        assert!(identical.validate().is_err());

        let nested = RelocationSpec::new(
            PathBuf::from("/tmp/source"),
            PathBuf::from("/tmp/source/child"),
        );
        assert!(nested.validate().is_err());

        let reserved = RelocationSpec::new(
            PathBuf::from(r"C:\data\source"),
            PathBuf::from(r"C:\data\CON"),
        );
        assert!(reserved.validate().is_err());

        let empty = RelocationSpec::new(PathBuf::new(), PathBuf::from("/tmp/dst"));
        assert!(empty.validate().is_err());
    }
}
