use bevy_app::prelude::*;
use std::collections::HashSet;

use super::*;
use crate::DesktopPlatformPlugin;

#[test]
fn windows_aumid_defaults_and_sanitizes_overrides_and_profiles() {
    assert_eq!(String::from(&AppIdentityConfig::default()), DEFAULT_APP_ID);
    assert_eq!(
        String::from(&AppIdentityConfig {
            override_id: None,
            profile_id: Some("personal".to_string()),
        }),
        "ai.vmux.Vmux"
    );
    assert_eq!(
        String::from(&AppIdentityConfig {
            override_id: None,
            profile_id: Some("work-team".to_string()),
        }),
        "ai.vmux.Vmux.work-team"
    );
    assert_eq!(
        String::from(&AppIdentityConfig {
            override_id: Some("  ..ai.vmux..Custom App\n.. ".to_string()),
            profile_id: Some("ignored".to_string()),
        }),
        "ai.vmux.CustomApp"
    );
    assert_eq!(
        String::from(&AppIdentityConfig {
            override_id: Some("   ...   ".to_string()),
            profile_id: None,
        }),
        DEFAULT_APP_ID
    );
    let oversized = String::from(&AppIdentityConfig {
        override_id: Some(format!("{}.tail", "a".repeat(WINDOWS_MAX_AUMID_LEN))),
        profile_id: None,
    });
    assert!(oversized.len() <= WINDOWS_MAX_AUMID_LEN);
    assert!(!oversized.ends_with('.'));

    let wide = Vec::<u16>::from(&AppIdentityConfig::default());
    assert_eq!(wide.last(), Some(&0));
    assert_eq!(
        String::from_utf16(&wide[..wide.len() - 1]).unwrap(),
        DEFAULT_APP_ID
    );
}

#[test]
fn linux_app_id_normalizes_reverse_dns_identifiers() {
    assert_eq!(String::from(&AppIdentityConfig::default()), DEFAULT_APP_ID);
    assert_eq!(
        String::from(&AppIdentityConfig {
            override_id: Some("ai.vmux.Vmux-Dev".to_string()),
            profile_id: None,
        }),
        "ai.vmux.Vmux-Dev"
    );
    assert_eq!(
        String::from(&AppIdentityConfig {
            override_id: Some("  \t..ai..vmux.App\r\n.. ".to_string()),
            profile_id: None,
        }),
        "ai.vmux.App"
    );
    assert_eq!(
        String::from(&AppIdentityConfig {
            override_id: Some("\0\n  ".to_string()),
            profile_id: None,
        }),
        DEFAULT_APP_ID
    );
}

#[test]
fn launch_argv_extracts_cli_deep_links_across_forms_and_rejects_subprocesses() {
    let argv = LaunchArgv {
        args: vec![
            "vmux://ignored-as-argv0".to_string(),
            "--profile".to_string(),
            "work".to_string(),
            "\"vmux://run?prompt=hello\"".to_string(),
            "--url=VMUX://open?url=https://vmux.ai".to_string(),
            "--open-url".to_string(),
            "'vmux://debug/'".to_string(),
            "--deep-link=vmux://run?prompt=hello".to_string(),
            "あああ".to_string(),
            "vmux://bad\nline".to_string(),
            "--".to_string(),
            "vmux://vm/docker/containers".to_string(),
        ],
    };
    assert!(!bool::from(&argv));
    assert_eq!(
        Vec::<String>::from(&argv),
        vec![
            "vmux://run?prompt=hello".to_string(),
            "VMUX://open?url=https://vmux.ai".to_string(),
            "vmux://debug/".to_string(),
            "vmux://vm/docker/containers".to_string(),
        ]
    );

    let subprocess = LaunchArgv {
        args: vec![
            "vmux_desktop.exe".to_string(),
            "--type=renderer".to_string(),
            "vmux://run?prompt=should-not-emit".to_string(),
        ],
    };
    assert!(bool::from(&subprocess));
    assert!(Vec::<String>::from(&subprocess).is_empty());
}

#[test]
fn windows_cef_layout_discovers_runtime_and_helper_in_priority_order() {
    let exe = PathBuf::from("/opt/vmux/vmux_desktop.exe");
    let helper = PathBuf::from("/opt/vmux/Vmux Helper.exe");
    let explicit_dir = PathBuf::from("/custom/cef");
    let files: HashSet<PathBuf> = [explicit_dir.join("libcef.dll"), helper.clone()]
        .into_iter()
        .collect();
    let query = CefLayoutQuery {
        exe_path: Some(exe.clone()),
        cef_path_env: Some("/custom/cef".to_string()),
        local_app_data: Some("/Users/alice/AppData/Local".to_string()),
        arch: "x86_64".to_string(),
        ..Default::default()
    };
    let layout = CefRuntimeLayout::from((&query, "windows", |path: &Path| files.contains(path)));
    assert_eq!(layout.runtime_dir, Some(explicit_dir.clone()));
    assert_eq!(layout.subprocess_exe, Some(helper));
    assert_eq!(layout.library_search_paths.first(), Some(&explicit_dir));

    let sibling_arch_dll = PathBuf::from("/opt/vmux/cef_windows_arm64/libcef.dll");
    let fallback_files: HashSet<PathBuf> = [sibling_arch_dll, exe.clone()].into_iter().collect();
    let arm_query = CefLayoutQuery {
        exe_path: Some(exe.clone()),
        cef_path_env: None,
        local_app_data: Some("/Users/alice/AppData/Local".to_string()),
        arch: "aarch64".to_string(),
        ..Default::default()
    };
    let arm_layout = CefRuntimeLayout::from((&arm_query, "windows", |path: &Path| {
        fallback_files.contains(path)
    }));
    assert_eq!(
        arm_layout.runtime_dir,
        Some(PathBuf::from("/opt/vmux/cef_windows_arm64"))
    );
    assert_eq!(arm_layout.subprocess_exe, Some(exe));
    assert_eq!(
        arm_layout.library_search_paths.first(),
        Some(&PathBuf::from("/opt/vmux/cef_windows_arm64"))
    );

    let local_app_dll = PathBuf::from("/Users/alice/AppData/Local/Vmux/cef/libcef.dll");
    let local_files: HashSet<PathBuf> = [local_app_dll].into_iter().collect();
    let local_layout = CefRuntimeLayout::from((&arm_query, "windows", |path: &Path| {
        local_files.contains(path)
    }));
    assert_eq!(
        local_layout.runtime_dir,
        Some(PathBuf::from("/Users/alice/AppData/Local/Vmux/cef"))
    );
}

#[test]
fn linux_cef_layout_discovers_ld_library_path_sibling_arch_and_xdg_data_home() {
    let exe = PathBuf::from("/usr/lib/vmux/vmux_desktop");
    let helper = PathBuf::from("/usr/lib/vmux/vmux-helper");
    let ld_dir = PathBuf::from("/opt/cef-sdk");
    let ld_files: HashSet<PathBuf> = [ld_dir.join("libcef.so"), helper.clone()]
        .into_iter()
        .collect();
    let query = CefLayoutQuery {
        exe_path: Some(exe.clone()),
        cef_path_env: None,
        ld_library_path: Some("/usr/local/lib:/opt/cef-sdk".to_string()),
        xdg_data_home: Some("/home/alice/.xdg-data".to_string()),
        home: Some("/home/alice".to_string()),
        arch: "x86_64".to_string(),
        ..Default::default()
    };
    let layout = CefRuntimeLayout::from((&query, "linux", |path: &Path| ld_files.contains(path)));
    assert_eq!(layout.runtime_dir, Some(ld_dir.clone()));
    assert_eq!(layout.subprocess_exe, Some(helper));
    assert_eq!(layout.library_search_paths.first(), Some(&ld_dir));

    let arch_dir = PathBuf::from("/usr/lib/vmux/cef_linux_x86_64");
    let arch_files: HashSet<PathBuf> = [arch_dir.join("libcef.so")].into_iter().collect();
    let arch_layout =
        CefRuntimeLayout::from((&query, "linux", |path: &Path| arch_files.contains(path)));
    assert_eq!(arch_layout.runtime_dir, Some(arch_dir));
    assert_eq!(arch_layout.subprocess_exe, Some(exe.clone()));

    let xdg_dir = PathBuf::from("/home/alice/.xdg-data/vmux/cef");
    let xdg_files: HashSet<PathBuf> = [xdg_dir.join("libcef.so")].into_iter().collect();
    let xdg_layout =
        CefRuntimeLayout::from((&query, "linux", |path: &Path| xdg_files.contains(path)));
    assert_eq!(xdg_layout.runtime_dir, Some(xdg_dir));

    let relative_xdg_query = CefLayoutQuery {
        exe_path: Some(exe),
        xdg_data_home: Some("relative/xdg".to_string()),
        home: Some("/home/alice".to_string()),
        arch: "aarch64".to_string(),
        ..Default::default()
    };
    let home_dir = PathBuf::from("/home/alice/.local/share/vmux/cef");
    let home_files: HashSet<PathBuf> = [home_dir.join("libcef.so")].into_iter().collect();
    let home_layout = CefRuntimeLayout::from((&relative_xdg_query, "linux", |path: &Path| {
        home_files.contains(path)
    }));
    assert_eq!(home_layout.runtime_dir, Some(home_dir));
}

#[test]
fn merged_ld_library_path_prepends_runtime_dir_without_duplicates() {
    let existing = Some(":/usr/lib:/opt/vmux/cef::/usr/local/lib:");
    let existing_layout = CefRuntimeLayout {
        runtime_dir: Some(PathBuf::from("/opt/vmux/cef")),
        ..Default::default()
    };
    assert_eq!(
        existing_layout.merged_ld_library_path(existing).as_deref(),
        Some("/opt/vmux/cef:/usr/lib:/usr/local/lib")
    );
    let new_layout = CefRuntimeLayout {
        runtime_dir: Some(PathBuf::from("/new/cef")),
        ..Default::default()
    };
    assert_eq!(
        new_layout.merged_ld_library_path(existing).as_deref(),
        Some("/new/cef:/usr/lib:/opt/vmux/cef:/usr/local/lib")
    );
    assert_eq!(
        CefRuntimeLayout::default().merged_ld_library_path(existing),
        None
    );
}

#[test]
fn desktop_platform_plugin_populates_runtime_config_at_startup() {
    let mut app = App::new();
    app.add_plugins(DesktopPlatformPlugin);
    app.update();

    let config = app
        .world_mut()
        .query::<&DesktopRuntimeConfig>()
        .single(app.world())
        .expect("DesktopRuntimeConfig component must be installed at startup");
    assert!(!config.app_id.is_empty());
}
