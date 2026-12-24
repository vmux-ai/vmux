use std::path::PathBuf;

use crate::ServicePaths;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ServiceRuntimeFiles {
    socket: PathBuf,
    pid: PathBuf,
    identity: PathBuf,
}

impl ServiceRuntimeFiles {
    pub fn remove(paths: &ServicePaths) {
        let files = Self {
            socket: paths.socket(),
            pid: paths.pid(),
            identity: paths.identity(),
        };
        let _ = std::fs::remove_file(files.socket);
        let _ = std::fs::remove_file(files.pid);
        let _ = std::fs::remove_file(files.identity);
    }
}
