use vmux_ecs::profile::ProfilePaths;
use vmux_path::BoundedFile;

const MAX_CATALOG_BYTES: u64 = 1024 * 1024;

pub(crate) struct AppearanceIo;

impl AppearanceIo {
    pub(crate) fn read_catalog(tags: [&str; 2]) -> Option<String> {
        let directory = ProfilePaths::current().config().join("locales");
        tags.into_iter().find_map(|tag| {
            let path = directory.join(format!("{tag}.ftl"));
            path.is_file()
                .then(|| BoundedFile::read_regular_to_string(&path, MAX_CATALOG_BYTES).ok())
                .flatten()
        })
    }
}
