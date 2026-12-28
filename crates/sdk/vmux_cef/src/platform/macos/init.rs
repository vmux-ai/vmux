#[cfg(not(feature = "debug"))]
use cef::library_loader::LibraryLoader;
use std::env;
use std::fs;
#[cfg(feature = "debug")]
use std::path::Path;
use std::path::PathBuf;
use std::process;
use std::ptr;

use bevy_app::App;
#[cfg(feature = "debug")]
use cef::ImplCommandLine;
use cef::args::Args;
use cef::{CommandLine, Settings, execute_process, initialize};

use super::message_loop::install_cef_app_protocol;
#[cfg(feature = "debug")]
use super::message_loop::{DebugLibraryLoader, load_debug_library};
use crate::{CefOsCryptKey, CefOsCryptKeyProvider};

type CefSetOsCryptKey = unsafe extern "C" fn(*const u8, usize, *const u8, usize) -> i32;

pub fn load_cef_browser_library(app: &mut App) {
    install_cef_app_protocol();
    #[cfg(feature = "debug")]
    {
        let loader = DebugLibraryLoader::new();
        assert!(load_debug_library(&loader));
        app.insert_non_send(loader);
    }
    #[cfg(not(feature = "debug"))]
    {
        let exe = env::current_exe().expect("current_exe for CEF browser library");
        let loader = LibraryLoader::new(&exe, false);
        assert!(loader.load());
        app.insert_non_send(loader);
    }
}

fn cef_framework_binary_path() -> PathBuf {
    #[cfg(feature = "debug")]
    {
        super::debug_chromium_embedded_framework_dir_path().join("Chromium Embedded Framework")
    }
    #[cfg(not(feature = "debug"))]
    {
        let exe = env::current_exe().expect("current_exe for CEF framework path");
        exe.parent()
            .and_then(|parent| parent.parent())
            .expect("macOS bundle Contents directory")
            .join("Frameworks")
            .join("Chromium Embedded Framework.framework")
            .join("Chromium Embedded Framework")
    }
}

pub fn configure_os_crypt(provider: CefOsCryptKeyProvider) {
    let path = cef_framework_binary_path();
    let library = unsafe { libloading::Library::new(&path) }
        .unwrap_or_else(|error| panic!("failed to open custom CEF at {}: {error}", path.display()));
    let key =
        provider().unwrap_or_else(|error| panic!("failed to unlock browser storage: {error}"));
    assert_eq!(
        key.current().len(),
        CefOsCryptKey::KEY_LENGTH,
        "custom CEF current encryption key has an invalid length"
    );
    let setter = unsafe {
        library
            .get::<CefSetOsCryptKey>(b"cef_set_os_crypt_keys\0")
            .unwrap_or_else(|error| {
                panic!("custom CEF Safe Storage API cef_set_os_crypt_keys is missing: {error}")
            })
    };
    let result = unsafe { setter(key.current().as_ptr(), key.current().len(), ptr::null(), 0) };
    assert_eq!(result, 1, "custom CEF rejected the browser encryption keys");
}

#[cfg(feature = "debug")]
fn main_bundle_path(executable: &Path) -> String {
    for path in executable.ancestors() {
        if path.extension().is_some_and(|extension| extension == "app") {
            return path.to_string_lossy().into_owned();
        }
    }
    String::new()
}

pub fn initialize_cef_platform(
    args: &Args,
    cef_app: &mut cef::App,
    root_cache_path: Option<&str>,
    locale: &str,
    accept_language_list: &str,
) {
    let ret = execute_process(Some(args.as_main_args()), Some(cef_app), ptr::null_mut());
    if ret >= 0 {
        process::exit(ret);
    }

    if let Some(path) = root_cache_path.filter(|p| !p.trim().is_empty()) {
        fs::create_dir_all(path)
            .unwrap_or_else(|e| panic!("failed to create root_cache_path directory '{path}': {e}"));
    }

    let browser_subprocess_path = {
        #[cfg(feature = "debug")]
        {
            let subprocess = super::debug_render_process_path();
            assert!(
                subprocess.is_file(),
                "CEF macOS debug render process missing at {}",
                subprocess.display(),
            );
            subprocess
                .to_str()
                .expect("debug render subprocess path must be UTF-8")
                .to_string()
        }
        #[cfg(not(feature = "debug"))]
        {
            let exe = env::current_exe().expect("current_exe for CEF helper");
            let app_name = exe
                .file_name()
                .and_then(|name| name.to_str())
                .expect("executable filename must be UTF-8");
            let helper = exe
                .parent()
                .and_then(|parent| parent.parent())
                .expect("macOS bundle Contents directory")
                .join("Frameworks")
                .join(format!("{app_name} Helper.app"))
                .join("Contents")
                .join("MacOS")
                .join(format!("{app_name} Helper"));
            helper
                .to_str()
                .expect("helper subprocess path must be UTF-8")
                .to_string()
        }
    };

    #[cfg(feature = "debug")]
    let framework_dir = super::debug_chromium_embedded_framework_dir_path();
    #[cfg(feature = "debug")]
    let framework_dir_str = framework_dir
        .to_str()
        .expect("debug framework directory path must be UTF-8");
    #[cfg(feature = "debug")]
    let bundle_path = env::current_exe()
        .map(|exe| main_bundle_path(&exe))
        .unwrap_or_default();

    let settings = Settings {
        #[cfg(feature = "debug")]
        framework_dir_path: framework_dir_str.into(),
        #[cfg(feature = "debug")]
        main_bundle_path: bundle_path.as_str().into(),
        browser_subprocess_path: browser_subprocess_path.as_str().into(),
        no_sandbox: true as _,
        root_cache_path: root_cache_path.unwrap_or_default().into(),
        locale: locale.into(),
        accept_language_list: accept_language_list.into(),
        background_color: 0x00000000,
        windowless_rendering_enabled: true as _,
        external_message_pump: true as _,
        disable_signal_handlers: true as _,
        log_severity: cef::LogSeverity::DISABLE,
        ..Default::default()
    };
    assert_eq!(
        initialize(
            Some(args.as_main_args()),
            Some(&settings),
            Some(cef_app),
            ptr::null_mut(),
        ),
        1,
        "cef_initialize failed: root_cache_path={root_cache_path:?}",
    );
}

pub fn configure_child_process_command_line(command_line: &mut CommandLine) {
    #[cfg(feature = "debug")]
    {
        let helper = super::debug_render_process_path();
        command_line.set_program(Some(&helper.to_string_lossy().as_ref().into()));
        command_line.append_switch(Some(&"no-sandbox".into()));
    }
    #[cfg(not(feature = "debug"))]
    let _ = command_line;
}

#[cfg(all(test, feature = "debug"))]
mod tests {
    use super::*;

    #[test]
    fn debug_subprocesses_share_the_hosts_main_bundle() {
        for (executable, expected) in [
            (
                "/tmp/worktree/target/debug/Vmux Dev.app/Contents/MacOS/vmux_desktop",
                "/tmp/worktree/target/debug/Vmux Dev.app",
            ),
            ("/tmp/worktree/target/debug/vmux_desktop", ""),
            ("/tmp/worktree.app-name/target/debug/vmux_desktop", ""),
        ] {
            assert_eq!(main_bundle_path(Path::new(executable)), expected);
        }
    }
}
