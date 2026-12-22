use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use super::*;

#[test]
fn windows_desktop_search_orders_override_sibling_localappdata_and_path() {
    let search = WindowsDesktopSearch {
        env_override: Some(r#" "C:\Custom\Vmux.exe" "#.to_string()),
        current_exe_dir: Some(PathBuf::from(r"C:\Bin")),
        local_app_data: Some(r"C:\Users\Alice\AppData\Local\".to_string()),
        path_entries: vec![PathBuf::from(r"C:\Tools"), PathBuf::from(r"C:\Bin")],
    };

    let candidates = search.candidates();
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
        search.explicit_override(),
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

    let resolved = search.resolve(|path| existing.contains(path));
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
    assert_eq!(bare.explicit_override(), None);
    let target = PathBuf::from("/usr/local/bin/CustomVmux.exe");
    assert_eq!(bare.resolve(|path| path == target), Some(target));
}

#[test]
fn windows_uri_handler_spec_builds_hkcu_entries_and_quotes_command_line() {
    let spec =
        WindowsUriHandlerSpec::new(r"C:\Users\Jane Doe\AppData\Local\Programs\Vmux\Vmux.exe")
            .unwrap();

    assert_eq!(spec.registry_root(), WINDOWS_URI_REGISTRY_ROOT);
    assert_eq!(
        spec.command_line(),
        r#""C:\Users\Jane Doe\AppData\Local\Programs\Vmux\Vmux.exe" "%1""#
    );
    assert_eq!(
        spec.default_icon(),
        r#""C:\Users\Jane Doe\AppData\Local\Programs\Vmux\Vmux.exe",0"#
    );

    let entries = spec.entries();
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

    let reg = spec.render_reg();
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
    let weird = WindowsUriHandlerSpec::new(r#"C:\My "App"\Vmux.exe"#).unwrap();
    assert_eq!(weird.command_line(), r#""C:\My \"App\"\Vmux.exe" "%1""#);

    let trailing = WindowsUriHandlerSpec::new(r"C:\Trailing\").unwrap();
    assert_eq!(trailing.command_line(), r#""C:\Trailing\\" "%1""#);

    let custom = WindowsUriHandlerSpec::new(r"C:\Vmux\Vmux.exe")
        .unwrap()
        .with_scheme("Vmux-Dev")
        .unwrap()
        .with_display_name("URL:Vmux Dev")
        .unwrap();
    assert_eq!(custom.registry_root(), r"HKCU\Software\Classes\vmux-dev");
    assert_eq!(custom.display_name, "URL:Vmux Dev");

    assert!(WindowsUriHandlerSpec::new("   ").is_err());
    assert!(WindowsUriHandlerSpec::new("C:\\Vmux\\Vmux.exe\nmalicious").is_err());
    assert!(WindowsUriHandlerSpec::new("C:\\Vmux\\Vmux.exe\0").is_err());
    assert!(
        WindowsUriHandlerSpec::new(r"C:\Vmux\Vmux.exe")
            .unwrap()
            .with_scheme("123bad")
            .is_err()
    );
    assert!(
        WindowsUriHandlerSpec::new(r"C:\Vmux\Vmux.exe")
            .unwrap()
            .with_scheme("vmux://")
            .is_err()
    );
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
        search.explicit_override(),
        Some(PathBuf::from("/opt/vmux/custom-desktop"))
    );
    assert_eq!(
        search.candidates(),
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
        search.resolve(|path| path == expected),
        Some(expected.clone())
    );
    assert_eq!(search.resolve(|_: &Path| false), None);
}

#[test]
fn xdg_data_dirs_resolves_xdg_data_home_and_falls_back_to_home_for_missing_or_relative() {
    let explicit = XdgDataDirs {
        xdg_data_home: Some("/custom/data/".to_string()),
        home: Some("/home/alice".to_string()),
    };
    assert_eq!(
        explicit.vmux_desktop_path(),
        Some(PathBuf::from("/custom/data/applications/vmux.desktop"))
    );

    let relative_xdg = XdgDataDirs {
        xdg_data_home: Some("relative/data".to_string()),
        home: Some("/home/alice".to_string()),
    };
    assert_eq!(
        relative_xdg.vmux_desktop_path(),
        Some(PathBuf::from(
            "/home/alice/.local/share/applications/vmux.desktop"
        ))
    );

    let home_only = XdgDataDirs {
        xdg_data_home: None,
        home: Some("/home/bob".to_string()),
    };
    assert_eq!(
        home_only.vmux_desktop_path(),
        Some(PathBuf::from(
            "/home/bob/.local/share/applications/vmux.desktop"
        ))
    );
    assert_eq!(home_only.desktop_entry_path("../evil.desktop"), None);
    assert_eq!(home_only.desktop_entry_path("sub/vmux.desktop"), None);
    assert_eq!(home_only.desktop_entry_path(""), None);

    let empty = XdgDataDirs::default();
    assert_eq!(empty.vmux_desktop_path(), None);
}

#[test]
fn linux_desktop_entry_spec_renders_freedesktop_manifest_and_uri_handler() {
    let spec = LinuxDesktopEntrySpec::new("/usr/bin/vmux-desktop").unwrap();
    assert_eq!(spec.mime_type(), "x-scheme-handler/vmux");
    assert_eq!(spec.exec_line(), "/usr/bin/vmux-desktop %u");
    assert_eq!(
        spec.xdg_mime_args(),
        vec!["default", "vmux.desktop", "x-scheme-handler/vmux"]
    );

    let rendered = spec.render();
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
    let spaced = LinuxDesktopEntrySpec::new("/opt/My Apps/vmux-desktop").unwrap();
    assert_eq!(spaced.exec_line(), "\"/opt/My Apps/vmux-desktop\" %u");

    let percent = LinuxDesktopEntrySpec::new("/opt/100%/vmux-desktop").unwrap();
    assert_eq!(percent.exec_line(), "/opt/100%%/vmux-desktop %u");

    let dollar = LinuxDesktopEntrySpec::new("/opt/$USER/vmux-desktop").unwrap();
    assert_eq!(dollar.exec_line(), "\"/opt/\\\\$USER/vmux-desktop\" %u");

    let backslash = LinuxDesktopEntrySpec::new(r"/opt/a\b/vmux-desktop").unwrap();
    assert_eq!(backslash.exec_line(), r#""/opt/a\\\\b/vmux-desktop" %u"#);
    assert!(
        backslash
            .render()
            .contains(r"TryExec=/opt/a\\b/vmux-desktop")
    );

    let quoted = LinuxDesktopEntrySpec::new(r#"/opt/a"b/vmux-desktop"#).unwrap();
    assert_eq!(quoted.exec_line(), r#""/opt/a\\"b/vmux-desktop" %u"#);

    let backtick = LinuxDesktopEntrySpec::new("/opt/a`b/vmux-desktop").unwrap();
    assert_eq!(backtick.exec_line(), "\"/opt/a\\\\`b/vmux-desktop\" %u");

    let single_quote = LinuxDesktopEntrySpec::new("/opt/alice's/vmux-desktop").unwrap();
    assert_eq!(single_quote.exec_line(), "\"/opt/alice's/vmux-desktop\" %u");

    assert!(LinuxDesktopEntrySpec::new("").is_err());
    assert!(LinuxDesktopEntrySpec::new("/usr/bin/vmux\nExec=evil").is_err());
    assert!(
        LinuxDesktopEntrySpec::new("/usr/bin/vmux-desktop")
            .unwrap()
            .with_scheme("bad scheme")
            .is_err()
    );
}
