use std::path::Path;

use bevy_ecs::prelude::Component;

use crate::event::FileGitState;

#[derive(Component, Clone, Debug, Default)]
pub struct GitDiffSource {
    pub content: String,
    pub dirty: bool,
}

#[cfg(feature = "ui")]
#[derive(Component, Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct GitDiffRevealRanges(pub(crate) Vec<(usize, usize)>);

#[derive(Component, Clone, Debug)]
pub struct FileGit {
    #[cfg(feature = "ui")]
    pub(crate) document: u64,
    #[cfg(feature = "ui")]
    pub(crate) generation: u64,
    pub status_applied: bool,
    #[cfg(feature = "ui")]
    pub(crate) revealed_diff: GitDiffRevealRanges,
    pub state: FileGitState,
}

impl<P: AsRef<Path>> From<(P, u64)> for FileGit {
    fn from((path, document): (P, u64)) -> Self {
        #[cfg(not(feature = "ui"))]
        let _ = document;
        Self {
            #[cfg(feature = "ui")]
            document,
            #[cfg(feature = "ui")]
            generation: 0,
            status_applied: false,
            #[cfg(feature = "ui")]
            revealed_diff: GitDiffRevealRanges::default(),
            state: FileGitState {
                path: path.as_ref().to_string_lossy().into_owned(),
                ..Default::default()
            },
        }
    }
}
