#[cfg(feature = "autostart")]
pub(crate) mod autostart {
    #[cfg(target_os = "linux")]
    pub(crate) use linux::PlatformAutostartPlugin;
    #[cfg(target_os = "macos")]
    pub(crate) use macos::PlatformAutostartPlugin;
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    pub(crate) use other::PlatformAutostartPlugin;
    #[cfg(target_os = "windows")]
    pub(crate) use windows::PlatformAutostartPlugin;

    #[cfg(target_os = "linux")]
    mod linux;
    #[cfg(target_os = "macos")]
    mod macos;
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    mod other;
    #[cfg(target_os = "windows")]
    mod windows;
}

#[cfg(feature = "installer")]
pub(crate) mod installer {
    #[cfg(not(any(unix, target_os = "windows")))]
    mod fallback;
    #[cfg(unix)]
    mod unix;
    #[cfg(any(target_os = "windows", test))]
    mod win32_spec;
    #[cfg(target_os = "windows")]
    mod windows;

    #[derive(Clone, Copy)]
    pub(crate) struct RegularReadFlagsApplied(pub(crate) ());

    #[derive(Clone, Copy)]
    pub(crate) struct RegularNonReparse(pub(crate) bool);

    #[derive(Clone, Copy)]
    pub(crate) struct ArchiveSymlinkCreated(pub(crate) ());

    #[derive(Clone, Copy)]
    pub(crate) struct ArchiveModeSet(pub(crate) ());

    #[derive(Clone, Copy)]
    pub(crate) struct SameFileVerified(pub(crate) ());

    #[cfg(feature = "installer-jobs")]
    #[derive(Clone, Copy)]
    pub(crate) struct ExecutableMarked(pub(crate) ());

    #[derive(Clone, Copy)]
    pub(crate) struct BinLinkStaged(pub(crate) ());

    #[derive(Clone, Copy)]
    pub(crate) struct StagedBinReplaced(pub(crate) ());

    #[cfg(feature = "installer-jobs")]
    #[derive(Clone, Copy)]
    pub(crate) struct CopiedBinMatched(pub(crate) bool);
}

#[cfg(feature = "notify")]
pub(crate) mod notify {
    #[cfg(target_os = "linux")]
    pub(crate) use linux::PlatformNotifyPlugin;
    #[cfg(target_os = "macos")]
    pub(crate) use macos::PlatformNotifyPlugin;
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    pub(crate) use other::PlatformNotifyPlugin;
    #[cfg(target_os = "windows")]
    pub(crate) use windows::PlatformNotifyPlugin;

    #[cfg(target_os = "linux")]
    mod linux;
    #[cfg(target_os = "macos")]
    mod macos;
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    mod other;
    #[cfg(target_os = "windows")]
    mod windows;
}

#[cfg(feature = "power")]
pub(crate) mod power {
    #[cfg(target_os = "linux")]
    pub(crate) use linux::{NativeAssertionGuard, PlatformPowerPlugin};
    #[cfg(target_os = "macos")]
    pub(crate) use macos::{NativeAssertionGuard, PlatformPowerPlugin};
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    pub(crate) use other::{NativeAssertionGuard, PlatformPowerPlugin};

    #[cfg(target_os = "linux")]
    mod linux;
    #[cfg(target_os = "macos")]
    mod macos;
    #[cfg(not(any(target_os = "macos", target_os = "linux")))]
    mod other;
}

#[cfg(feature = "shell")]
pub(crate) mod shell {
    use bevy_ecs::prelude::{With, Without};
    use bevy_ecs::query::QueryFilter;
    use vmux_ecs::Operation;
    use vmux_job::BlockingTaskRunning;

    use crate::shell::ShellTaskOutcome;

    #[cfg(target_os = "linux")]
    pub(crate) use linux::LinuxShellPlatformPlugin as ShellPlatformPlugin;
    #[cfg(target_os = "macos")]
    pub(crate) use macos::MacOsShellPlatformPlugin as ShellPlatformPlugin;
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    pub(crate) use other::FallbackShellPlatformPlugin as ShellPlatformPlugin;
    #[cfg(target_os = "windows")]
    pub(crate) use windows::WindowsShellPlatformPlugin as ShellPlatformPlugin;

    #[cfg(target_os = "linux")]
    mod linux;
    #[cfg(target_os = "macos")]
    mod macos;
    #[cfg(not(any(target_os = "macos", target_os = "linux", target_os = "windows")))]
    mod other;
    #[cfg(target_os = "windows")]
    mod windows;

    #[derive(QueryFilter)]
    pub(super) struct IdleShellOperation {
        _operation: With<Operation>,
        _not_running: Without<BlockingTaskRunning<ShellTaskOutcome>>,
    }
}
