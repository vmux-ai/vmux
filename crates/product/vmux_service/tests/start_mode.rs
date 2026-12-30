use std::env;
use std::path::PathBuf;

use vmux_service::DaemonBinary;
use vmux_service::registry::{Backend, RequiresRegistrationFn};

#[test]
fn start_mode_depends_on_profile_bundle_and_inherited_environment() {
    let variables = ["VMUX_DATA_DIR", "VMUX_TEST", "VMUX_PROFILE"];
    let previous = variables.map(env::var_os);
    for name in variables {
        unsafe { env::remove_var(name) };
    }
    let service_app = PathBuf::from(
        "/Applications/Vmux.app/Contents/Library/LoginItems/Vmux Service.app/Contents/MacOS/Vmux Service",
    );
    let main_app = PathBuf::from("/Applications/Vmux.app/Contents/MacOS/Vmux");
    let dev_binary = PathBuf::from("/Users/x/repo/target/debug/vmux_service");
    let plain_binary = PathBuf::from("/usr/local/bin/vmux_service");

    for (profile, exe, expected) in [
        ("release", &service_app, true),
        ("release", &main_app, true),
        ("local", &service_app, false),
        ("dev", &main_app, false),
        ("release", &dev_binary, false),
        ("release", &plain_binary, false),
    ] {
        let binary = DaemonBinary::from(exe.as_path());
        let backend = Backend::from(&binary);

        assert_eq!(RequiresRegistrationFn::from(&backend)(profile), expected);
    }
    let bundled = DaemonBinary::from(main_app.as_path());
    for (name, value) in [
        ("VMUX_DATA_DIR", "/tmp/copied workspace"),
        ("VMUX_TEST", "1"),
        ("VMUX_PROFILE", "work"),
    ] {
        unsafe { env::set_var(name, value) };
        let backend = Backend::from(&bundled);
        assert!(!RequiresRegistrationFn::from(&backend)("release"));
        unsafe { env::remove_var(name) };
    }
    for (name, value) in variables.into_iter().zip(previous) {
        unsafe {
            match value {
                Some(value) => env::set_var(name, value),
                None => env::remove_var(name),
            }
        }
    }
}
