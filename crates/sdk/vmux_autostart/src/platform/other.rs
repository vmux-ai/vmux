use std::path::{Path, PathBuf};

use super::AutostartPlatform;
use crate::{AutostartConfig, AutostartError, AutostartState};

pub(crate) struct Platform;

impl AutostartPlatform for Platform {
    fn default_root() -> Option<PathBuf> {
        None
    }

    fn enable(
        _config: &AutostartConfig,
        _root_override: Option<&Path>,
    ) -> Result<AutostartState, AutostartError> {
        Err(AutostartError::UnsupportedPlatform)
    }

    fn disable(
        _config: &AutostartConfig,
        _root_override: Option<&Path>,
    ) -> Result<AutostartState, AutostartError> {
        Err(AutostartError::UnsupportedPlatform)
    }

    fn query(
        _config: &AutostartConfig,
        _root_override: Option<&Path>,
    ) -> Result<AutostartState, AutostartError> {
        Err(AutostartError::UnsupportedPlatform)
    }
}
