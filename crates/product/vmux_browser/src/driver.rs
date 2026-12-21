use vmux_ecs::profile::ProfilePaths;
use vmux_path::BoundedFile;

const MAX_CATALOG_BYTES: u64 = 1024 * 1024;

pub(crate) struct AppearanceIo;

impl AppearanceIo {
    pub(crate) fn read_catalog(tags: [&str; 2]) -> Option<String> {
        let directory = ProfilePaths::current().config().join("locales");
        for tag in tags {
            let path = directory.join(format!("{tag}.ftl"));
            if std::fs::metadata(&path).is_ok_and(|meta| meta.is_file())
                && let Ok(content) = BoundedFile::read_regular_to_string(&path, MAX_CATALOG_BYTES)
            {
                return Some(content);
            }
        }
        None
    }
}
