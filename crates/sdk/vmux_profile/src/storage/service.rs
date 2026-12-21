use crate::ServicePaths;

pub struct ServiceRuntimeFiles;

impl ServiceRuntimeFiles {
    pub fn remove(paths: &ServicePaths) {
        let _ = std::fs::remove_file(paths.socket());
        let _ = std::fs::remove_file(paths.pid());
        let _ = std::fs::remove_file(paths.identity());
    }
}
