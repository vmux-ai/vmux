#![cfg(feature = "dx")]

#[cfg(not(feature = "runtime"))]
use std::env;
#[cfg(any(unix, not(feature = "runtime")))]
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
#[cfg(unix)]
use std::path::Path;
#[cfg(any(unix, not(feature = "runtime")))]
use std::path::PathBuf;
#[cfg(any(unix, not(feature = "runtime")))]
use std::process;
#[cfg(not(feature = "runtime"))]
use std::process::Child;
#[cfg(unix)]
use std::str::from_utf8;
use std::sync::{Condvar, Mutex};
#[cfg(not(feature = "runtime"))]
use std::thread;
#[cfg(any(unix, not(feature = "runtime")))]
use std::time::Duration;
#[cfg(not(feature = "runtime"))]
use std::time::Instant;

use assert_cmd::Command;
#[cfg(all(unix, not(feature = "runtime")))]
use vmux_job::process::ProcessGroup;

#[path = "dx/bootstrap.rs"]
mod bootstrap;
#[cfg(unix)]
#[path = "dx/builder.rs"]
mod builder;
#[path = "dx/bundle.rs"]
mod bundle;
#[cfg(all(unix, feature = "ci-syntax"))]
#[path = "dx/ci_native.rs"]
mod ci_native;
#[cfg(unix)]
#[path = "dx/example.rs"]
mod example;
#[path = "dx/packaging.rs"]
mod packaging;
#[cfg(unix)]
#[path = "dx/screenshot.rs"]
mod screenshot;
#[path = "dx/setup.rs"]
mod setup;
#[cfg(unix)]
#[path = "dx/tailwind.rs"]
mod tailwind;
#[path = "dx/workspace.rs"]
mod workspace;

static FIXTURES: (Mutex<u8>, Condvar) = (Mutex::new(0), Condvar::new());

struct Permit;

impl Permit {
    fn acquire() -> Self {
        let mut active = FIXTURES.0.lock().unwrap();
        while *active >= 4 {
            active = FIXTURES.1.wait(active).unwrap();
        }
        *active += 1;
        Self
    }
}

impl Drop for Permit {
    fn drop(&mut self) {
        let mut active = FIXTURES.0.lock().unwrap();
        *active -= 1;
        FIXTURES.1.notify_one();
    }
}

#[cfg(not(feature = "runtime"))]
struct WorkspaceFixture {
    _directory: vmux_test::TempDir,
    root: PathBuf,
    _permit: Permit,
}

#[cfg(not(feature = "runtime"))]
impl WorkspaceFixture {
    fn new() -> Self {
        let permit = Permit::acquire();
        let directory = vmux_test::TempDir::new("vmux-cli-dx").unwrap();
        let root = directory.path().join("workspace with spaces");
        fs::create_dir_all(root.join("bin")).unwrap();
        let fixture = Self {
            _directory: directory,
            root,
            _permit: permit,
        };
        fs::write(fixture.root.join("Cargo.toml"), "[workspace]\nmembers = []\n[workspace.metadata.vmux.dx]\nproviders = [{name = 'fixtures', package = 'fixture-provider', binary = 'provider-bin', manifest = 'provider.ron'}]\n").unwrap();
        fixture.manifest("fixtures", "fixture");
        fixture.tool("cargo", "target=\nhost=\nwhile [ $# -gt 0 ]; do case \"$1\" in --target-dir) shift; target=$1;; --target) shift; host=$1;; esac; shift; done\nmkdir -p \"$target/$host/debug\"\ncp \"$VMUX_WORKSPACE_TEST_ROOT/provider-template\" \"$target/$host/debug/provider-bin\"\nchmod 755 \"$target/$host/debug/provider-bin\"\nprintf 'compiled\\n' >> \"$VMUX_WORKSPACE_TEST_ROOT/compiled\"\n");
        fs::write(fixture.root.join("provider-template"), "#!/bin/sh\nif [ \"$2\" = hold ]; then printf '%s' \"$$\" > \"$VMUX_WORKSPACE_TEST_ROOT/started\"; exec sleep 60; fi\nprintf '%s\\n' \"$@\"\n").unwrap();
        fs::set_permissions(
            fixture.root.join("provider-template"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        fixture
    }

    fn manifest(&self, name: &str, id: &str) {
        fs::write(
            self.root.join("provider.ron"),
            format!(
                r#"(
            cli: Some((commands: [(
                id: "{id}", name: "{name}", subcommand_required: true,
                arguments: [(id: "root", long: Some("root"), global: true)],
                commands: [(
                    id: "{id}.echo", name: "echo",
                    arguments: [(id: "forward", index: Some(1), trailing: true)],
                ), (id: "{id}.hold", name: "hold")],
            )])),
        )"#
            ),
        )
        .unwrap();
    }

    fn tool(&self, name: &str, body: &str) {
        let path = self.root.join("bin").join(name);
        fs::write(&path, format!("#!/bin/sh\nset -eu\n{body}")).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn command(&self) -> process::Command {
        let mut command = process::Command::new(env!("CARGO_BIN_EXE_vmux"));
        command
            .current_dir(&self.root)
            .env(
                "PATH",
                format!(
                    "{}:{}",
                    self.root.join("bin").display(),
                    env::var("PATH").unwrap()
                ),
            )
            .env("VMUX_WORKSPACE_TEST_ROOT", &self.root)
            .env("VMUX_BUILD_STORAGE_MIN_GIB", "0")
            .env("VMUX_BUILD_STORAGE_WARN_GIB", "0");
        command
    }

    fn run(&self, arguments: &[&str]) -> Command {
        let mut command = Command::from_std(self.command());
        command.args(arguments).timeout(Duration::from_secs(30));
        command
    }
}

#[cfg(not(feature = "runtime"))]
struct WorkspaceChild(Child);

#[cfg(not(feature = "runtime"))]
impl Drop for WorkspaceChild {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_some() {
            return;
        }
        unsafe {
            libc::kill(self.0.id() as i32, libc::SIGINT);
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline {
            if self.0.try_wait().ok().flatten().is_some() {
                return;
            }
            thread::sleep(Duration::from_millis(20));
        }
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

#[cfg(unix)]
struct Fixture {
    directory: vmux_test::TempDir,
    root: PathBuf,
    target: PathBuf,
    _permit: Permit,
}

#[cfg(unix)]
impl Fixture {
    fn new() -> Self {
        let permit = Permit::acquire();
        let directory = vmux_test::TempDir::new("vmux-cli-dx").unwrap();
        let root = directory.path().join("checkout with spaces");
        let target = directory.path().join("target with spaces");
        fs::create_dir_all(&root).unwrap();
        fs::create_dir_all(&target).unwrap();
        let source = Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(4)
            .unwrap();
        for name in [
            "Cargo.toml",
            "Cargo.lock",
            "vmux.toml",
            "tool-versions.env",
            "cef/manifest.toml",
            "crates/product/app/vmux_desktop/Cargo.toml",
            "packaging/macos/Info.plist",
            "packaging/macos/usage-descriptions.plist",
            "packaging/macos/VmuxDev.entitlements",
            "packaging/macos/Vmux.entitlements",
            "crates/sdk/vmux_vm/hypervisor.entitlements",
            "packaging/macos/Vmux.icns",
            "packaging/macos/tray.png",
            "packaging/macos/dmg-background.png",
            "packaging/macos/crash_reporter.cfg",
            "packaging/macos/ai.vmux.service.plist",
            "packaging/ios/Assets.xcassets/AppIcon.appiconset/AppIcon-1024.png",
            "packaging/ios/Assets.xcassets/AppIcon.appiconset/Contents.json",
            "packaging/ios/Info.plist",
            "packaging/ios/LaunchScreen.storyboard",
            "packaging/ios/PrivacyInfo.xcprivacy",
            "packaging/ios/Vmux.entitlements",
        ] {
            let destination = root.join(name);
            fs::create_dir_all(destination.parent().unwrap()).unwrap();
            fs::copy(source.join(name), destination).unwrap();
        }
        fs::create_dir_all(root.join("crates/product/app/vmux_cli")).unwrap();
        fs::write(
            root.join("crates/product/app/vmux_cli/Cargo.toml"),
            "[package]\nname = \"vmux_cli\"\nversion = \"0.0.35\"\n",
        )
        .unwrap();
        let fixture = Self {
            directory,
            root,
            target,
            _permit: permit,
        };
        let git = process::Command::new("git")
            .arg("-C")
            .arg(&fixture.root)
            .args(["init", "-b", "main"])
            .output()
            .unwrap();
        assert!(git.status.success());
        fixture.script("git", "#!/bin/sh\ncase \"$*\" in *'rev-parse --short=7 HEAD'*) printf '9999999\\n';; *) exec /usr/bin/git \"$@\";; esac\n");
        fixture.script("cargo", r#"#!/bin/sh
[ "${RUSTC_WRAPPER:-}" != sccache ] || [ "${CARGO_INCREMENTAL:-0}" != 1 ] || exit 73
case "$1" in
  -V|--version) printf 'cargo 1.90.0\n'; exit 0 ;;
  build|rustc)
    [ "${FAIL_BUILD:-0}" != 1 ] || exit 42
    if [ -n "${TEST_BUILD_ENV:-}" ]; then printf '%s' "${CEF_PATH:-}" > "$TEST_BUILD_ENV"; fi
    case "$*" in *--release*) profile=release;; *cef-helper*) profile=cef-helper;; *) profile=debug;; esac
    output="$CARGO_TARGET_DIR/${CARGO_BUILD_TARGET:+$CARGO_BUILD_TARGET/}$profile"
    mkdir -p "$output"
    for binary in vmux vmux_vm vmux_service vmux_desktop bevy_cef_debug_render_process; do
      printf '#!/bin/sh\nexit 0\n' > "$output/$binary"
      chmod +x "$output/$binary"
    done
    printf '%s\n' "$*" >> "$TEST_BUILD_LOG"
    ;;
  packager)
    [ "${FAIL_PACKAGE:-0}" != 1 ] || exit 43
    printf '%s\n' "$*" >> "$TEST_BUILD_LOG"
    "$VMUX_DX_BIN" internal package-binaries || exit $?
    python3 - "$3" <<'PY'
import json, pathlib, plistlib, sys
config = json.loads(sys.argv[1])
app = pathlib.Path(config["out-dir"]) / (config["product-name"] + ".app")
(app / "Contents/MacOS").mkdir(parents=True)
(app / "Contents/Frameworks").mkdir()
for binary in config["binaries"]:
    name = binary["path"]
    (app / "Contents/MacOS" / name).write_text("fixture executable " + name)
(app / "Contents/Info.plist").write_bytes(plistlib.dumps({"CFBundleIdentifier":config["identifier"], "CFBundleDisplayName":config["product-name"], "CFBundleName":config["product-name"]}))
PY
    ;;
  *) exit 0 ;;
esac
"#);
        fixture.script("rustup", "#!/bin/sh\nprintf 'rustup 1.28.0\\n'\n");
        fixture.script("rustc", "#!/bin/sh\nprintf 'rustc 1.90.0 fixture\\n'\n");
        fixture.script("curl", "#!/bin/sh\nexit 99\n");
        fixture.script("tailwindcss", "#!/bin/sh\nprintf 'tailwindcss v4.2.4\\n'\n");
        fixture.script("lipo", "#!/bin/sh\nprintf 'arm64\\n'\n");
        let cef_manifest: toml::Table = fs::read_to_string(source.join("cef/manifest.toml"))
            .unwrap()
            .parse()
            .unwrap();
        let cef_version = cef_manifest["cef_version"].as_str().unwrap();
        let cef_parts: Vec<u64> = cef_version
            .split('.')
            .map(|part| part.parse::<u64>().unwrap())
            .collect();
        let cef_compat = format!("{}.0.{}", cef_parts[0] * 10 + cef_parts[1], cef_parts[2]);
        fixture.script(
            "otool",
            &format!(
                "#!/bin/sh\nprintf 'fixture (compatibility version {cef_compat}, current version {cef_compat})\\n'\n"
            ),
        );
        fixture.script(
            "nm",
            "#!/bin/sh\nprintf '000 T _cef_set_os_crypt_keys\\n'\n",
        );
        fixture.script("file", "#!/bin/sh\nprintf 'Mach-O fixture\\n'\n");
        fixture.script("install_name_tool", "#!/bin/sh\nexit 0\n");
        fixture.script("codesign", "#!/bin/sh\nprintf '%s\\n' \"$*\" >> \"$TEST_SIGN_LOG\"\n[ \"${FAIL_SIGNATURE:-0}\" != 1 ] || exit 44\n[ \"$1\" != --display ] || printf certificate > codesign0\n");
        fixture.script(
            "security",
            r#"#!/bin/sh
printf '%s\n' "$*" >> "$TEST_SECURITY_LOG"
case "$1" in
  list-keychains) [ "${4:-}" = -s ] || printf '"login.keychain-db"\n"system.keychain"\n' ;;
  find-identity) printf '1) fixture "fixture"\n' ;;
  import) [ "${FAIL_IMPORT:-0}" != 1 ] || exit 45 ;;
esac
"#,
        );
        fixture.script("open", "#!/bin/sh\nfor arg do app=$arg; done\ntest -f \"$app/Contents/MacOS/vmux_desktop\" || exit 1\nprintf '%s\\n' \"$app\" >> \"$TEST_OPEN_LOG\"\n");
        fixture.script("lsof", "#!/bin/sh\nprintf 'p%s\\nn/\\n' $$\n");
        fixture.script("ps", "#!/bin/sh\nprintf '%s fixture\\n' $$\n");
        fixture.script(
            "cargo-packager",
            "#!/bin/sh\nprintf 'cargo-packager 0.11.9\\n'\n",
        );
        fixture.script("bevy_cef_bundle_app", r#"#!/bin/sh
if [ "$1" = --version ]; then printf 'bevy_cef_bundle_app 0.8.1\n'; exit 0; fi
while [ "$#" -gt 0 ]; do case "$1" in --app) app=$2; shift;; --cef-framework) framework=$2; shift;; esac; shift; done
cp -R "$framework" "$app/Contents/Frameworks/"
for helper in "vmux_desktop Helper" "vmux_desktop Helper (Renderer)"; do
    contents="$app/Contents/Frameworks/$helper.app/Contents"
    mkdir -p "$contents/MacOS"
    printf '%s' "$helper" > "$contents/MacOS/$helper"
    printf '%s' '<?xml version="1.0"?><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>fixture.helper</string></dict></plist>' > "$contents/Info.plist"
done
"#);
        let framework = fixture
            .directory
            .path()
            .join("Chromium Embedded Framework.framework");
        fs::create_dir_all(framework.join("Resources/en.lproj")).unwrap();
        fs::create_dir_all(framework.join("Libraries")).unwrap();
        fs::write(framework.join("Chromium Embedded Framework"), "fixture").unwrap();
        fs::set_permissions(
            framework.join("Chromium Embedded Framework"),
            fs::Permissions::from_mode(0o755),
        )
        .unwrap();
        for dir in ["crates/sdk/vmux_cef", "patches/bevy_window-0.20.1"] {
            fs::create_dir_all(fixture.root.join(dir)).unwrap();
        }
        let dist = fixture.root.join("crates/sdk/vmux_ui/dist");
        let mut stamp = String::new();
        for name in [
            "assets/index.css",
            "assets/theme.css",
            "assets/favicons/tools.svg",
        ] {
            let path = dist.join(name);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, name).unwrap();
            let output = process::Command::new("shasum")
                .args(["-a", "256"])
                .arg(path)
                .output()
                .unwrap();
            assert!(output.status.success());
            let hash = from_utf8(&output.stdout)
                .unwrap()
                .split_whitespace()
                .next()
                .unwrap();
            stamp.push_str(&format!("{hash}  {name}\n"));
        }
        fs::write(dist.join(".bundle-stamp"), stamp).unwrap();
        fixture.script("plist-buddy", "#!/bin/sh\nexit 0\n");
        fixture
    }

    fn script(&self, name: &str, source: &str) {
        let path = self.root.join("bin").join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, source).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    #[cfg(any(target_os = "macos", not(feature = "runtime")))]
    fn native(&self, program: &str) -> process::Command {
        let mut command = process::Command::new(program);
        command.current_dir(&self.root).env(
            "PATH",
            format!("{}:/usr/bin:/bin", self.root.join("bin").display()),
        );
        command
    }

    fn bootstrap(&self) {
        for (group, name) in [
            ("sdk", "vmux_dx"),
            ("product/app", "vmux_cli"),
            ("sdk", "vmux_feature"),
            ("sdk", "vmux_ecs"),
            ("sdk", "vmux_api"),
            ("sdk", "vmux_channel"),
            ("sdk", "vmux_job"),
            ("sdk", "vmux_store"),
            ("sdk", "vmux_task"),
            ("sdk", "vmux_time"),
            ("sdk", "vmux_macro"),
        ] {
            let path = self.root.join("crates").join(group).join(name);
            fs::create_dir_all(path.join("src")).unwrap();
            fs::write(
                path.join("Cargo.toml"),
                format!("[package]\nname = '{name}'\nversion = '0.0.0'\n"),
            )
            .unwrap();
            fs::write(path.join("src/lib.rs"), "pub struct BootstrapFixture;\n").unwrap();
        }
        self.script(
            "cargo",
            r#"#!/bin/sh
set -eu
while [ "$#" -gt 0 ]; do case "$1" in --target-dir) target=$2; shift;; esac; shift; done
mkdir -p "$target/debug"
cp "$BOOTSTRAP_ROOT/handoff" "$target/debug/vmux"
chmod 755 "$target/debug/vmux"
printf compiled > "$BOOTSTRAP_ROOT/bootstrap-compiled"
"#,
        );
        fs::write(
            self.root.join("handoff"),
            r#"#!/bin/sh
set -eu
for lock in "$VMUX_TARGET_LOCK_ROOT"/*.lock; do [ ! -s "$lock" ] || exit 29; done
printf '%s\n' "$VMUX_DX_HANDOFF" "$BOOTSTRAP_ORIGINAL" "$@"
"#,
        )
        .unwrap();
    }

    #[cfg(target_os = "macos")]
    fn ios_tools(&self) {
        self.script(
            "plist-buddy",
            "#!/bin/sh\nexec /usr/libexec/PlistBuddy \"$@\"\n",
        );
        self.script("xcrun", r#"#!/usr/bin/env python3
import pathlib,plistlib,shutil,sys
args=sys.argv[1:]
if '--show-sdk-version' in args:
    print('18.0'); raise SystemExit
if '--show-sdk-build-version' in args:
    print('22A'); raise SystemExit
output=pathlib.Path(args[args.index('--compile')+1])
if args[0]=='actool':
    output.mkdir(parents=True,exist_ok=True)
    selected=pathlib.Path(args[1])/'AppIcon.appiconset/AppIcon-1024.png'
    shutil.copyfile(selected,output/'Assets.car')
    shutil.copyfile(selected,output/'AppIcon60x60@2x.png')
    with open(args[args.index('--output-partial-info-plist')+1],'wb') as target:
        plistlib.dump({'CFBundleIcons':{'CFBundlePrimaryIcon':{'CFBundleIconName':'AppIcon'}}},target)
elif args[0]=='ibtool':
    shutil.copyfile(args[1],output)
else:
    raise SystemExit('unsupported xcrun fixture arguments')
"#);
        self.script(
            "xcodebuild",
            "#!/bin/sh\nprintf 'Xcode 16.1\\nBuild version 16B40\\n'\n",
        );
        self.script("sw_vers", "#!/bin/sh\nprintf '24A\\n'\n");
    }

    fn command(&self) -> Command {
        let mut command = Command::cargo_bin("vmux").unwrap();
        command.timeout(Duration::from_secs(30));
        command
            .current_dir(&self.root)
            .env(
                "PATH",
                format!("{}:/usr/bin:/bin", self.root.join("bin").display()),
            )
            .env("CARGO_TARGET_DIR", &self.target)
            .env(
                "CEF_FRAMEWORK_DIR",
                self.directory
                    .path()
                    .join("Chromium Embedded Framework.framework"),
            )
            .env(
                "VMUX_CEF_HELPER_CACHE",
                self.directory.path().join("helper-cache"),
            )
            .env("VMUX_CEF_SDK_CACHE", self.directory.path().join("cef-sdk"))
            .env("APPLE_SIGNING_IDENTITY", "fixture")
            .env("PLIST_BUDDY", self.root.join("bin/plist-buddy"))
            .env("VMUX_BUILD_STORAGE_MIN_GIB", "0")
            .env("VMUX_BUILD_STORAGE_WARN_GIB", "0")
            .env("VMUX_BUILD_STORAGE_CACHE_GIB", "1000000")
            .env("VMUX_DISABLE_SCCACHE", "1")
            .env("SKIP_NOTARIZE", "1")
            .env("TEST_BUILD_LOG", self.root.join("build.log"))
            .env("TEST_SECURITY_LOG", self.root.join("security.log"))
            .env("TEST_SIGN_LOG", self.root.join("signing.log"))
            .env("TEST_OPEN_LOG", self.root.join("open.log"));
        for key in [
            "VMUX_TARGET_LOCK_OWNER_PID",
            "VMUX_TARGET_LOCK_TARGET",
            "VMUX_BUILD_STORAGE_ROOT",
            "VMUX_BUILD_STORAGE_TARGET",
            "CARGO_BUILD_TARGET",
            "VMUX_DATA_DIR",
            "APPLE_CERTIFICATE",
            "APPLE_CERTIFICATE_PASSWORD",
        ] {
            command.env_remove(key);
        }
        command
    }
}

#[cfg(all(unix, not(feature = "runtime")))]
struct OwnedGroup(i32);

#[cfg(all(unix, not(feature = "runtime")))]
impl Drop for OwnedGroup {
    fn drop(&mut self) {
        if let Ok(pid) = u32::try_from(self.0) {
            ProcessGroup::kill_pid(pid);
        }
    }
}
