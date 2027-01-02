use std::fs;

use crate::ServicePaths;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ServiceRuntimeFiles;

impl From<&ServicePaths> for ServiceRuntimeFiles {
    fn from(paths: &ServicePaths) -> Self {
        let _ = fs::remove_file(&paths.socket);
        let _ = fs::remove_file(&paths.pid);
        let _ = fs::remove_file(&paths.identity);
        Self
    }
}
