# `vmux_crash`

Pure Data-Oriented Bevy ECS crash reporting plugin with structured JSON/RON panic report serialization, bounded breadcrumbs, local crash-report directory retention, `$HOME` path scrubbing, startup recovery scanning, and strict opt-in upload consent gating.

Part of the [Vmux Framework](https://vmux.ai/docs/framework) pure-Rust Bevy ECS + Dioxus application SDK.

## Capabilities

- **Pure ECS state**: `CrashConfig`, `CrashReportFormat`, `BreadcrumbRing`, `PendingCrashReports`, `CrashReport`, and `CrashBreadcrumb`.
- **Typed messages**: `RecordBreadcrumbRequest`, `ScanCrashReportsRequest`, `CrashReportsDiscovered`, `WriteCrashReportRequest`, `CrashReportPersisted`, `PurgeCrashReportsRequest`, and `CrashUploadRequested`.
- **Privacy & retention**: `$HOME` / `USERPROFILE` path scrubbing to `~`, atomic private (`0600`) writes, bounded file reads, automatic oldest-first retention eviction beyond `max_retained_reports`, and consent-gated upload emission (`CrashConsent::OptInUpload` only).
- **Non-blocking I/O**: All filesystem operations execute inside `vmux_job::Job` workers managed by `JobPlugin`.

## License

Dual-licensed under `MIT OR Apache-2.0`.
