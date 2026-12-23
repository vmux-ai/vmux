use std::path::Path;

use super::AutostartPlatform;
use crate::{AutostartConfig, AutostartError, AutostartState};

pub(crate) struct Platform;

impl AutostartPlatform for Platform {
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
