use bevy_app::{App, Plugin};
use bevy_ecs::prelude::{Entity, Name, With};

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
pub use frame::{WindowedFrameMailbox, WindowedFrameRect, WindowedPageFrames};
pub use mailbox::{
    HostedPageLifecycle, PageConsoleMailbox, PageConsoleReceiver, PageConsoleSender,
    PageConsoleUpdate, PageLifecycleBatch, PageLifecycleBatchEnvelope, PageLifecycleEnvelope,
    PageLifecycleKey, PageLifecycleMailbox, PageLifecycleReceiver, PageLifecycleSender,
    PageMetadataMailbox, PageMetadataReceiver, PageMetadataSender, PageMetadataUpdate,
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
        app.add_plugins(WebviewAutomationPlugin);
        if app
            .world_mut()
            .query_filtered::<Entity, With<WindowedPageFrames>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Windowed page frames"),
                WindowedPageFrames::default(),
            ));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<PublishedWindowDragRegions>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Published window drag regions"),
                PublishedWindowDragRegions::default(),
            ));
        }
    }
}
