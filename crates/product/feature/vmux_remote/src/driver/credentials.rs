use std::path::Path;

pub(crate) struct CredentialsFile;

impl CredentialsFile {
    pub(crate) fn read(path: &Path) -> Result<Option<String>, String> {
        match std::fs::read_to_string(path) {
            Ok(raw) => Ok(Some(raw)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.to_string()),
        }
    }

    pub(crate) fn write(path: &Path, body: &[u8]) -> Result<(), String> {
        vmux_path::AtomicFile::write_private(path, body).map_err(|error| error.to_string())
    }

    pub(crate) fn remove(path: &Path) -> Result<(), String> {
        match std::fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error.to_string()),
        }
    }
}
