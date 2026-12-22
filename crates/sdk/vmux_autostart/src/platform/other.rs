use std::path::Path;

use super::AutostartPlatform;
use crate::{AutostartConfig, AutostartState};

pub(crate) struct Platform;

impl AutostartPlatform for Platform {
    fn enable(
        _config: &AutostartConfig,
        _root_override: Option<&Path>,
    ) -> Result<AutostartState, String> {
        Err("autostart is unsupported on this platform".to_string())
    }

    fn disable(
        _config: &AutostartConfig,
        _root_override: Option<&Path>,
    ) -> Result<AutostartState, String> {
        Err("autostart is unsupported on this platform".to_string())
    }

    fn query(
        _config: &AutostartConfig,
        _root_override: Option<&Path>,
    ) -> Result<AutostartState, String> {
        Err("autostart is unsupported on this platform".to_string())
    }
}
