# `vmux_webview`

Engine-agnostic Bevy ECS core for webview DOM automation, structured page snapshots, interaction scripts, cross-thread lifecycle/metadata/console mailboxes, windowed frame hit-testing, window drag regions, and cookie-consent rejection.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK. Works with both lightweight Wry (`vmux_page`) and Chromium/CEF (`bevy_cef`) backends with zero product dependencies.

## Features

- `WebviewPlugin` and `WebviewAutomationPlugin` with chained `PageAutomationSet` stages (`Prepare -> Dispatch -> RejectUnclaimed -> Drain -> Record -> Complete`) plus console/network buffer recording and unclaimed-request rejection.
- Pure DOM snapshot normalization (`RawSnapshot` -> `Snapshot`), incremental `PageDigest`, and the `NATIVE_DOM_SNAPSHOT_JS` collector script.
- Composable browser interaction script builders (`InteractionScript`, `ScrollScript`, `KeyChordScript`).
- Thread-safe mailboxes for metadata, lifecycle batches, and console streams (`PageMetadataMailbox`, `PageLifecycleMailbox`, `PageConsoleMailbox`) plus `HostedPageLifecycle`.
- Engine-agnostic `WindowedFrameRect`, `WindowedPageFrames`, `PublishedWindowDragRegions`, `WindowDragRegion`, and `CookieConsentUrl`.

## License

Dual-licensed under `MIT OR Apache-2.0`.
