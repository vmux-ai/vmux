use std::collections::BTreeSet;
use std::path::PathBuf;

use super::*;

fn exec_line_of(spec: &LinuxDesktopEntrySpec) -> String {
    String::from(spec)
        .lines()
        .find_map(|line| line.strip_prefix("Exec="))
        .unwrap()
        .to_string()
}

fn command_line_of(spec: &WindowsUriHandlerSpec) -> String {
    Vec::<WindowsRegistryEntry>::from(spec)
        .into_iter()
        .find(|entry| entry.key.ends_with(r"\shell\open\command"))
        .unwrap()
        .value
}

#[test]
fn windows_desktop_search_orders_override_sibling_localappdata_and_path() {
    let search = WindowsDesktopSearch {
        env_override: Some(r#" "C:\Custom\Vmux.exe" "#.to_string()),
        current_exe_dir: Some(PathBuf::from(r"C:\Bin")),
        local_app_data: Some(r"C:\Users\Alice\AppData\Local\".to_string()),
        path_entries: vec![PathBuf::from(r"C:\Tools"), PathBuf::from(r"C:\Bin")],
    };

    let candidates = Vec::<PathBuf>::from(&search);
    assert_eq!(
        candidates,
        vec![
            PathBuf::from(r"C:\Custom\Vmux.exe"),
            PathBuf::from(r"C:\Bin").join("vmux_desktop.exe"),
            PathBuf::from(r"C:\Bin").join("Vmux.exe"),
            PathBuf::from(r"C:\Users\Alice\AppData\Local\Programs\Vmux\Vmux.exe"),
            PathBuf::from(r"C:\Users\Alice\AppData\Local\Programs\Vmux\vmux_desktop.exe"),
            PathBuf::from(r"C:\Tools").join("vmux_desktop.exe"),
            PathBuf::from(r"C:\Tools").join("Vmux.exe"),
        ]
    );
    assert_eq!(
        Option::<PathBuf>::from(&search),
        Some(PathBuf::from(r"C:\Custom\Vmux.exe"))
    );
}

#[test]
fn windows_desktop_search_resolves_first_existing_candidate_and_bare_override() {
    let existing = BTreeSet::from([
        PathBuf::from(r"C:\Users\Jane Doe\AppData\Local\Programs\Vmux\Vmux.exe"),
        PathBuf::from(r"C:\Tools").join("Vmux.exe"),
    ]);
    let search = WindowsDesktopSearch {
        env_override: None,
        current_exe_dir: Some(PathBuf::from(r"C:\Bin")),
        local_app_data: Some(r"C:\Users\Jane Doe\AppData\Local".to_string()),
        path_entries: vec![PathBuf::from(r"C:\Tools")],
    };

    let resolved = Vec::<PathBuf>::from(&search)
        .into_iter()
        .find(|path| existing.contains(path));
    assert_eq!(
        resolved,
        Some(PathBuf::from(
            r"C:\Users\Jane Doe\AppData\Local\Programs\Vmux\Vmux.exe"
        ))
    );

    let bare = WindowsDesktopSearch {
        env_override: Some("CustomVmux.exe".to_string()),
        current_exe_dir: Some(PathBuf::from("/opt/vmux")),
        local_app_data: Some("/tmp/local".to_string()),
        path_entries: vec![PathBuf::from("/usr/local/bin")],
    };
    assert_eq!(Option::<PathBuf>::from(&bare), None);
    let target = PathBuf::from("/usr/local/bin/CustomVmux.exe");
    assert_eq!(
        Vec::<PathBuf>::from(&bare)
            .into_iter()
            .find(|path| path == &target),
        Some(target)
    );
}

#[test]
fn windows_uri_handler_spec_builds_hkcu_entries_and_quotes_command_line() {
    let spec =
        WindowsUriHandlerSpec::try_from(r"C:\Users\Jane Doe\AppData\Local\Programs\Vmux\Vmux.exe")
            .unwrap();

    let entries = Vec::<WindowsRegistryEntry>::from(&spec);
    assert_eq!(entries[0].key, WINDOWS_URI_REGISTRY_ROOT);
    assert_eq!(
        entries,
        vec![
            WindowsRegistryEntry {
                key: r"HKCU\Software\Classes\vmux".to_string(),
                value_name: None,
                value: "URL:Vmux Protocol".to_string(),
            },
            WindowsRegistryEntry {
                key: r"HKCU\Software\Classes\vmux".to_string(),
                value_name: Some("URL Protocol".to_string()),
                value: String::new(),
            },
            WindowsRegistryEntry {
                key: r"HKCU\Software\Classes\vmux\DefaultIcon".to_string(),
                value_name: None,
                value: r#""C:\Users\Jane Doe\AppData\Local\Programs\Vmux\Vmux.exe",0"#.to_string(),
            },
            WindowsRegistryEntry {
                key: r"HKCU\Software\Classes\vmux\shell\open\command".to_string(),
                value_name: None,
                value: r#""C:\Users\Jane Doe\AppData\Local\Programs\Vmux\Vmux.exe" "%1""#
                    .to_string(),
            },
        ]
    );

    let reg = String::from(&spec);
    assert!(reg.starts_with("Windows Registry Editor Version 5.00\r\n\r\n"));
    assert!(reg.contains("[HKEY_CURRENT_USER\\Software\\Classes\\vmux]\r\n"));
    assert!(reg.contains("\"URL Protocol\"=\"\"\r\n"));
    assert!(reg.contains("[HKEY_CURRENT_USER\\Software\\Classes\\vmux\\shell\\open\\command]\r\n"));
    assert!(reg.contains(
        "@=\"\\\"C:\\\\Users\\\\Jane Doe\\\\AppData\\\\Local\\\\Programs\\\\Vmux\\\\Vmux.exe\\\" \\\"%1\\\"\"\r\n"
    ));
}

#[test]
fn windows_uri_handler_spec_escapes_embedded_quotes_trailing_backslashes_and_rejects_invalid() {
    let weird = WindowsUriHandlerSpec::try_from(r#"C:\My "App"\Vmux.exe"#).unwrap();
    assert_eq!(command_line_of(&weird), r#""C:\My \"App\"\Vmux.exe" "%1""#);

    let trailing = WindowsUriHandlerSpec::try_from(r"C:\Trailing\").unwrap();
    assert_eq!(command_line_of(&trailing), r#""C:\Trailing\\" "%1""#);

    let custom =
        WindowsUriHandlerSpec::try_from((r"C:\Vmux\Vmux.exe", "Vmux-Dev", "URL:Vmux Dev")).unwrap();
    let custom_entries = Vec::<WindowsRegistryEntry>::from(&custom);
    assert_eq!(custom_entries[0].key, r"HKCU\Software\Classes\vmux-dev");
    assert_eq!(custom.display_name, "URL:Vmux Dev");

    assert!(WindowsUriHandlerSpec::try_from("   ").is_err());
    assert!(WindowsUriHandlerSpec::try_from("C:\\Vmux\\Vmux.exe\nmalicious").is_err());
    assert!(WindowsUriHandlerSpec::try_from("C:\\Vmux\\Vmux.exe\0").is_err());
    assert!(WindowsUriHandlerSpec::try_from((r"C:\Vmux\Vmux.exe", "123bad", "URL:Vmux")).is_err());
    assert!(WindowsUriHandlerSpec::try_from((r"C:\Vmux\Vmux.exe", "vmux://", "URL:Vmux")).is_err());
}

#[test]
fn linux_desktop_search_orders_override_sibling_and_path_without_duplicates() {
    let search = LinuxDesktopSearch {
        env_override: Some(" /opt/vmux/custom-desktop ".to_string()),
        current_exe_dir: Some(PathBuf::from("/usr/local/bin")),
        path_entries: vec![
            PathBuf::from("/usr/local/bin"),
            PathBuf::from("/usr/bin"),
            PathBuf::new(),
        ],
    };

    assert_eq!(
        Option::<PathBuf>::from(&search),
        Some(PathBuf::from("/opt/vmux/custom-desktop"))
    );
    assert_eq!(
        Vec::<PathBuf>::from(&search),
        vec![
            PathBuf::from("/opt/vmux/custom-desktop"),
            PathBuf::from("/usr/local/bin/vmux-desktop"),
            PathBuf::from("/usr/local/bin/vmux_desktop"),
            PathBuf::from("/usr/bin/vmux-desktop"),
            PathBuf::from("/usr/bin/vmux_desktop"),
        ]
    );

    let expected = PathBuf::from("/usr/bin/vmux_desktop");
    assert_eq!(
        Vec::<PathBuf>::from(&search)
            .into_iter()
            .find(|path| path == &expected),
        Some(expected.clone())
    );
    assert_eq!(
        Vec::<PathBuf>::from(&search).into_iter().find(|_| false),
        None
    );
}

#[test]
fn xdg_data_dirs_resolves_xdg_data_home_and_falls_back_to_home_for_missing_or_relative() {
    let explicit = XdgDataDirs {
        xdg_data_home: Some("/custom/data/".to_string()),
        home: Some("/home/alice".to_string()),
    };
    assert_eq!(
        Option::<PathBuf>::from(&explicit),
        Some(PathBuf::from("/custom/data/applications/vmux.desktop"))
    );

    let relative_xdg = XdgDataDirs {
        xdg_data_home: Some("relative/data".to_string()),
        home: Some("/home/alice".to_string()),
    };
    assert_eq!(
        Option::<PathBuf>::from(&relative_xdg),
        Some(PathBuf::from(
            "/home/alice/.local/share/applications/vmux.desktop"
        ))
    );

    let home_only = XdgDataDirs {
        xdg_data_home: None,
        home: Some("/home/bob".to_string()),
    };
    assert_eq!(
        Option::<PathBuf>::from(&home_only),
        Some(PathBuf::from(
            "/home/bob/.local/share/applications/vmux.desktop"
        ))
    );
    assert_eq!(
        Option::<PathBuf>::from(XdgDesktopEntryQuery(&home_only, "../evil.desktop")),
        None
    );
    assert_eq!(
        Option::<PathBuf>::from(XdgDesktopEntryQuery(&home_only, "sub/vmux.desktop")),
        None
    );
    assert_eq!(
        Option::<PathBuf>::from(XdgDesktopEntryQuery(&home_only, "")),
        None
    );

    let empty = XdgDataDirs::default();
    assert_eq!(Option::<PathBuf>::from(&empty), None);
}

#[test]
fn linux_desktop_entry_spec_renders_freedesktop_manifest_and_uri_handler() {
    let spec = LinuxDesktopEntrySpec::try_from("/usr/bin/vmux-desktop").unwrap();
    assert_eq!(exec_line_of(&spec), "/usr/bin/vmux-desktop %u");
    assert_eq!(
        Vec::<String>::from(&spec),
        vec!["default", "vmux.desktop", "x-scheme-handler/vmux"]
    );

    let rendered = String::from(&spec);
    assert_eq!(
        rendered,
        concat!(
            "[Desktop Entry]\n",
            "Version=1.0\n",
            "Type=Application\n",
            "Name=Vmux\n",
            "Comment=AI-native workspace for terminals, editors, browsers, and agents\n",
            "Exec=/usr/bin/vmux-desktop %u\n",
            "TryExec=/usr/bin/vmux-desktop\n",
            "Icon=vmux\n",
            "Terminal=false\n",
            "Categories=Development;IDE;TerminalEmulator;\n",
            "MimeType=x-scheme-handler/vmux;\n",
            "StartupWMClass=vmux\n",
            "StartupNotify=true\n",
        )
    );
}

#[test]
fn linux_desktop_entry_spec_escapes_exec_reserved_chars_percent_and_backslashes() {
    let spaced = LinuxDesktopEntrySpec::try_from("/opt/My Apps/vmux-desktop").unwrap();
    assert_eq!(exec_line_of(&spaced), "\"/opt/My Apps/vmux-desktop\" %u");

    let percent = LinuxDesktopEntrySpec::try_from("/opt/100%/vmux-desktop").unwrap();
    assert_eq!(exec_line_of(&percent), "/opt/100%%/vmux-desktop %u");

    let dollar = LinuxDesktopEntrySpec::try_from("/opt/$USER/vmux-desktop").unwrap();
    assert_eq!(exec_line_of(&dollar), "\"/opt/\\\\$USER/vmux-desktop\" %u");

    let backslash = LinuxDesktopEntrySpec::try_from(r"/opt/a\b/vmux-desktop").unwrap();
    assert_eq!(exec_line_of(&backslash), r#""/opt/a\\\\b/vmux-desktop" %u"#);
    assert!(String::from(&backslash).contains(r"TryExec=/opt/a\\b/vmux-desktop"));

    let quoted = LinuxDesktopEntrySpec::try_from(r#"/opt/a"b/vmux-desktop"#).unwrap();
    assert_eq!(exec_line_of(&quoted), r#""/opt/a\\"b/vmux-desktop" %u"#);

    let backtick = LinuxDesktopEntrySpec::try_from("/opt/a`b/vmux-desktop").unwrap();
    assert_eq!(exec_line_of(&backtick), "\"/opt/a\\\\`b/vmux-desktop\" %u");

    let single_quote = LinuxDesktopEntrySpec::try_from("/opt/alice's/vmux-desktop").unwrap();
    assert_eq!(
        exec_line_of(&single_quote),
        "\"/opt/alice's/vmux-desktop\" %u"
    );

    assert!(LinuxDesktopEntrySpec::try_from("").is_err());
    assert!(LinuxDesktopEntrySpec::try_from("/usr/bin/vmux\nExec=evil").is_err());
    assert!(LinuxDesktopEntrySpec::try_from(("/usr/bin/vmux-desktop", "bad scheme")).is_err());
}
