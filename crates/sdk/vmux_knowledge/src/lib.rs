#[cfg(feature = "host")]
use bevy_app::{App, Plugin};

#[cfg(feature = "host")]
pub use graph::{
    Anchor, Backlink, BrokenLink, IncomingLinks, IndexReady, KnowledgeGraphPlugin, LinkTarget,
    LiveIndex, Lookup, MatchedAnchorLine, MaterializeSnapshot, MissingLinkResolution, Note,
    NoteIndex, NoteLink, NoteText, ResolvedLink, ResolvedNoteEntity, RetireIndex, SearchHit,
    SearchMatch, SearchMatcher, UnlinkedMentions,
};
pub use markdown::MarkdownMetadata;
#[cfg(feature = "host")]
pub use markdown::{Frontmatter, FrontmatterApply, PropertyEdit};
#[cfg(feature = "host")]
pub use rename::{
    ApplyRename, KnowledgeRenamePlugin, PrepareRename, RenameComplete, RenamePrepared,
};
#[cfg(feature = "host")]
pub use storage::{
    AgentEnvConfig, MemoriesDir, OpenedVaultNote, PatchedVaultNote, RawNote, RawSnapshot,
    SkillsDir, UserVault, Vault, VaultIo, WrittenVaultNote,
};
pub use vmux_markdown::{
    DocumentLink, FrontmatterEditError, FrontmatterProperty, LinkSyntax, PropertyKind,
};

#[cfg(feature = "host")]
mod graph;
mod markdown;
pub mod outline;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
mod rename;
#[cfg(feature = "host")]
mod storage;
#[cfg(feature = "host")]
mod watch;

#[cfg(feature = "host")]
pub struct KnowledgePlugin;

#[cfg(feature = "host")]
impl Plugin for KnowledgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            KnowledgeGraphPlugin,
            KnowledgeRenamePlugin,
            watch::VaultWatchPlugin,
        ));
    }
}
