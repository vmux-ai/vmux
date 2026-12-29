use std::error::Error;
use std::fmt;
use std::path::{Path, PathBuf};

use vmux_path::{WindowsHomeEnv, WindowsPathValidator};

use crate::Product;

#[derive(Clone, Copy)]
pub(crate) struct WindowsDataBase<'a>(pub(crate) Option<&'a str>, pub(crate) &'a Path);

impl From<WindowsDataBase<'_>> for PathBuf {
    fn from(input: WindowsDataBase<'_>) -> Self {
        input
            .0
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(Self::from)
            .unwrap_or_else(|| input.1.join("AppData").join("Local"))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WindowsProfileLayout {
    pub local_app_data: PathBuf,
    pub home: PathBuf,
    pub product_data_name: String,
    pub product_config_name: String,
    pub remote_data_name: String,
}

impl
    From<(
        Option<&str>,
        Option<&str>,
        Option<&str>,
        Option<&str>,
        Option<&str>,
    )> for WindowsProfileLayout
{
    fn from(
        (local_app_data, userprofile, homedrive, homepath, home): (
            Option<&str>,
            Option<&str>,
            Option<&str>,
            Option<&str>,
            Option<&str>,
        ),
    ) -> Self {
        let resolved_home = WindowsHomeEnv {
            userprofile,
            homedrive,
            homepath,
            home,
        }
        .resolve()
        .unwrap_or_else(|| PathBuf::from(r"C:\"));
        let resolved_local =
            PathBuf::from(WindowsDataBase(local_app_data, resolved_home.as_path()));
        Self {
            local_app_data: resolved_local,
            home: resolved_home,
            product_data_name: Product::data_name().to_string(),
            product_config_name: Product::config_name().to_string(),
            remote_data_name: Product::remote_data_name().to_string(),
        }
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

impl TryFrom<&RelocationSpec> for () {
    type Error = RelocationError;

    fn try_from(spec: &RelocationSpec) -> Result<Self, Self::Error> {
        if spec.source.as_os_str().is_empty() || spec.target.as_os_str().is_empty() {
            return Err(RelocationError::EmptyPath);
        }
        if spec.source.parent().is_none() || spec.source.file_name().is_none() {
            return Err(RelocationError::InvalidSourcePath);
        }
        if spec.target.parent().is_none() || spec.target.file_name().is_none() {
            return Err(RelocationError::InvalidTargetPath);
        }
        if spec.source == spec.target {
            return Err(RelocationError::SamePath);
        }
        if spec.target.starts_with(&spec.source) {
            return Err(RelocationError::TargetInsideSource);
        }
        for path in [&spec.source, &spec.target] {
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
    use crate::Profile;

    #[test]
    fn resolves_localappdata_data_cache_config_and_profile_layout() {
        let layout = WindowsProfileLayout::from((
            Some(r"C:\Users\alice\AppData\Local"),
            Some(r"C:\Users\alice"),
            None,
            None,
            None,
        ));
        assert_eq!(layout.home, Path::new(r"C:\Users\alice"));
        assert_eq!(
            layout.local_app_data,
            Path::new(r"C:\Users\alice\AppData\Local")
        );
        let data_dir = layout.local_app_data.join(&layout.product_data_name);
        assert_eq!(
            data_dir,
            PathBuf::from(r"C:\Users\alice\AppData\Local").join(Product::data_name())
        );
        assert_eq!(
            data_dir.join("cache"),
            PathBuf::from(r"C:\Users\alice\AppData\Local")
                .join(Product::data_name())
                .join("cache")
        );
        assert_eq!(
            layout.home.join(&layout.product_config_name),
            PathBuf::from(r"C:\Users\alice").join(Product::config_name())
        );
        assert_eq!(
            layout.local_app_data.join(&layout.remote_data_name),
            PathBuf::from(r"C:\Users\alice\AppData\Local").join(Product::remote_data_name())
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
    fn falls_back_to_userprofile_and_homedrive_when_localappdata_missing() {
        let from_userprofile =
            WindowsProfileLayout::from((None, Some(r"C:\Users\bob"), None, None, None));
        assert_eq!(
            from_userprofile.local_app_data,
            PathBuf::from(r"C:\Users\bob").join("AppData").join("Local")
        );

        let from_homedrive =
            WindowsProfileLayout::from((Some("  "), None, Some("D:"), Some(r"\Users\carol"), None));
        assert_eq!(from_homedrive.home, Path::new(r"D:\Users\carol"));
        assert_eq!(
            from_homedrive.local_app_data,
            PathBuf::from(r"D:\Users\carol")
                .join("AppData")
                .join("Local")
        );
    }

    #[test]
    fn relocation_spec_validates_bounds_and_rejects_reserved_names() {
        let valid = RelocationSpec {
            source: PathBuf::from(r"C:\Users\alice\AppData\Local\Vmux\old"),
            target: PathBuf::from(r"C:\Users\alice\AppData\Local\Vmux\new"),
        };
        assert!(<()>::try_from(&valid).is_ok());

        let identical = RelocationSpec {
            source: PathBuf::from("/tmp/same"),
            target: PathBuf::from("/tmp/same"),
        };
        assert!(<()>::try_from(&identical).is_err());

        let nested = RelocationSpec {
            source: PathBuf::from("/tmp/source"),
            target: PathBuf::from("/tmp/source/child"),
        };
        assert!(<()>::try_from(&nested).is_err());

        let reserved = RelocationSpec {
            source: PathBuf::from(r"C:\data\source"),
            target: PathBuf::from(r"C:\data\CON"),
        };
        assert!(<()>::try_from(&reserved).is_err());

        let empty = RelocationSpec {
            source: PathBuf::new(),
            target: PathBuf::from("/tmp/dst"),
        };
        assert!(<()>::try_from(&empty).is_err());
    }
}
