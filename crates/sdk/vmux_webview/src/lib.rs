use bevy_app::{App, Plugin};

pub use automation::{
    PageAutomationSet, PageConsoleBuffer, PageConsoleEntry, PageConsoleRecorded,
    PageDispatchedEvals, PageDispatchedSnapshots, PageDocRevision, PageEvalCompleted,
    PageEvalDispatch, PageNetworkBuffer, PageNetworkEntry, PageNetworkRecorded, PageScriptDispatch,
    PageSnapshotCompleted, PageSnapshotDispatch, WebviewAutomationPlugin,
};
pub use cookie_consent::{AUTO_REJECT_COOKIE_BANNERS_JS, CookieConsentUrl};
pub use dom_snapshot::{
    NATIVE_DOM_SNAPSHOT_JS, PageDigest, PageHeading, PageReference, RawDomNode, RawSnapshot,
    RawViewport, SnapNode, Snapshot, Viewport,
};
pub use drag::{PublishedWindowDragRegions, WindowDragRegion};
pub use frame::{
    WindowedFrameRect, WindowedPageFrames, WindowedPageFramesQuery, WindowedPageFramesStore,
};
pub use mailbox::{
    HostedPageLifecycle, HostedPageLifecycleState, PageConsoleMailbox, PageConsoleReceiver,
    PageConsoleSender, PageConsoleUpdate, PageLifecycleBatch, PageLifecycleBatchEnvelope,
    PageLifecycleEnvelope, PageLifecycleKey, PageLifecycleMailbox, PageLifecycleReceiver,
    PageLifecycleSender, PageMetadataMailbox, PageMetadataReceiver, PageMetadataSender,
    PageMetadataUpdate,
};
pub use scripts::{InteractionScript, KeyChordScript, ScrollScript};

pub mod automation;
pub mod cookie_consent;
pub mod dom_snapshot;
pub mod drag;
pub mod frame;
pub mod mailbox;
pub mod scripts;

pub struct WebviewPlugin;

impl Plugin for WebviewPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<WindowedPageFrames>()
            .init_resource::<PublishedWindowDragRegions>()
            .add_plugins(WebviewAutomationPlugin);
    }
}
