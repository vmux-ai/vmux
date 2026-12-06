use super::*;
#[cfg(target_os = "macos")]
use predicates::prelude::*;

#[test]
#[cfg(target_os = "macos")]
fn package_rejects_corrupted_copied_web_assets_and_preserves_previous_release() {
    let fixture = Fixture::new();
    fixture.script(
        "cp",
        r#"#!/bin/sh
/bin/cp "$@" || exit $?
for destination do :; done
case "$destination" in
  */webview-apps/_shared) printf corrupt > "$destination/assets/index.css" ;;
esac
"#,
    );
    let app = fixture.target.join("release/Vmux (9999999).app");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("sentinel"), "previous artifact").unwrap();
    fixture
        .command()
        .args(["build", "-p", "local"])
        .assert()
        .failure()
        .stderr(predicate::str::contains(
            "Stylesheet checksum or file coverage mismatch",
        ));
    assert_eq!(
        std::fs::read_to_string(app.join("sentinel")).unwrap(),
        "previous artifact"
    );
}

#[test]
#[cfg(target_os = "macos")]
fn bundle_verification_refuses_a_missing_vm_helper() {
    let fixture = Fixture::new();
    fixture
        .command()
        .args(["build", "-p", "local"])
        .assert()
        .success();
    let app = fixture.target.join("release/Vmux (9999999).app");
    fixture
        .command()
        .args(["internal", "verify-bundle", "--"])
        .arg(&app)
        .assert()
        .success();
    std::fs::remove_file(app.join("Contents/MacOS/vmux_vm")).unwrap();
    fixture
        .command()
        .args(["internal", "verify-bundle", "--"])
        .arg(&app)
        .assert()
        .failure();
}

#[test]
#[cfg(target_os = "macos")]
fn fast_ci_packages_publish_verified_signed_apps_with_native_resources() {
    for (event, reference, preflight) in [
        ("pull_request", "refs/pull/1/merge", ""),
        ("push", "refs/heads/feature", "true"),
    ] {
        let fixture = Fixture::new();
        fixture
            .command()
            .args(["build", "-p", "release"])
            .env("VMUX_CI_FAST_PACKAGE", "1")
            .env("GITHUB_EVENT_NAME", event)
            .env("GITHUB_REF", reference)
            .env("VMUX_CI_PREFLIGHT", preflight)
            .env("IS_RELEASE_PR", "0")
            .assert()
            .success();
        let app = fixture.target.join("release/Vmux.app");
        assert!(
            app.join("Contents/Frameworks/Chromium Embedded Framework.framework")
                .is_dir()
        );
        assert!(
            app.join("Contents/Library/LoginItems/Vmux Service.app/Contents/MacOS/Vmux Service")
                .is_file()
        );
        assert!(
            app.join("Contents/Library/LaunchAgents/ai.vmux.service.plist")
                .is_file()
        );
        let log = std::fs::read_to_string(fixture.root.join("build.log")).unwrap();
        assert!(
            log.lines()
                .any(|line| line.starts_with("packager ") && line.ends_with("--formats app"))
        );
        fixture
            .command()
            .args(["build", "-p", "release"])
            .env("VMUX_CI_FAST_PACKAGE", "1")
            .env("GITHUB_EVENT_NAME", event)
            .env("GITHUB_REF", reference)
            .env("VMUX_CI_PREFLIGHT", preflight)
            .env("IS_RELEASE_PR", "0")
            .env("FAIL_SIGNATURE", "1")
            .assert()
            .failure();
        assert!(
            app.join("Contents/Library/LaunchAgents/ai.vmux.service.plist")
                .is_file()
        );
    }
}

#[test]
#[cfg(unix)]
fn storage_refusal_happens_before_native_prerequisites_or_build_processes() {
    let fixture = Fixture::new();
    fixture
        .command()
        .args(["build"])
        .env("VMUX_BUILD_STORAGE_MIN_GIB", "1000000")
        .env("VMUX_BUILD_STORAGE_WARN_GIB", "1000000")
        .assert()
        .failure();
    assert!(!fixture.root.join("build.log").exists());
    assert!(!fixture.root.join("security.log").exists());
}

#[test]
#[cfg(unix)]
fn nightly_versions_sort_between_the_current_and_next_stable_release() {
    let fixture = Fixture::new();
    let output = fixture
        .command()
        .args([
            "internal",
            "nightly-version",
            "--",
            "0.0.34",
            "20260921",
            "42",
            "1",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
    let value = std::str::from_utf8(&output.stdout).unwrap().trim();
    let nightly = semver::Version::parse(value).unwrap();
    assert!(nightly > semver::Version::parse("0.0.34").unwrap());
    assert!(nightly < semver::Version::parse("0.0.35").unwrap());
    for args in [
        ["0.0.34", "20260921", "042", "1"],
        ["0.0.34", "date", "42", "1"],
        ["not-semver", "20260921", "42", "1"],
    ] {
        fixture
            .command()
            .args(["internal", "nightly-version", "--"])
            .args(args)
            .assert()
            .failure();
    }
}

#[test]
#[cfg(unix)]
fn target_seed_identity_is_independent_of_a_symlinked_checkout_path() {
    let fixture = Fixture::new();
    let link = fixture.directory.path().join("linked checkout");
    std::os::unix::fs::symlink(&fixture.root, &link).unwrap();
    let first = fixture
        .command()
        .args(["internal", "target-seed-key"])
        .output()
        .unwrap();
    let second = fixture
        .command()
        .current_dir(link)
        .args(["internal", "target-seed-key"])
        .output()
        .unwrap();
    assert!(first.status.success() && second.status.success());
    assert_eq!(first.stdout, second.stdout);
}

#[test]
#[cfg(unix)]
fn target_relocation_updates_cef_metadata_without_rewriting_other_build_products() {
    let fixture = Fixture::new();
    let staging = fixture.directory.path().join("staging");
    let source = fixture.directory.path().join("source");
    let original = fixture.directory.path().join("original");
    let destination = fixture.directory.path().join("destination");
    let cache = staging.join("debug/build/cef-dll-sys-test/out/build/CMakeCache.txt");
    let fingerprint = staging
        .join("debug/.fingerprint/cef-dll-sys-test/run-build-script-build-script-build.json");
    let dep = staging.join("debug/deps/cef_dll_sys-test.d");
    let other = staging.join("debug/build/other/output");
    for path in [&cache, &fingerprint, &dep, &other] {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, format!("{}\n", original.display())).unwrap();
    }
    std::fs::write(
        &cache,
        format!(
            "CMAKE_CACHEFILE_DIR:INTERNAL={}/debug/build/cef-dll-sys-test/out/build\n",
            original.display()
        ),
    )
    .unwrap();
    let mut command = fixture.command();
    command
        .args(["internal", "relocate-target", "--"])
        .arg(&staging)
        .arg(&source)
        .arg(&destination)
        .assert()
        .success();
    for path in [&cache, &fingerprint, &dep] {
        assert!(
            std::fs::read_to_string(path)
                .unwrap()
                .contains(&destination.display().to_string())
        );
    }
    assert_eq!(
        std::fs::read_to_string(other).unwrap(),
        format!("{}\n", original.display())
    );
}

#[test]
fn package_executables_have_one_main_binary_and_no_case_insensitive_name_collision() {
    let source =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../vmux_desktop/Cargo.toml");
    let manifest: toml::Table = std::fs::read_to_string(source).unwrap().parse().unwrap();
    let binaries = manifest["package"]["metadata"]["packager"]["binaries"]
        .as_array()
        .unwrap();
    let mut names = std::collections::BTreeSet::new();
    let mut main = None;
    for binary in binaries {
        let path = binary["path"].as_str().unwrap();
        assert!(
            names.insert(path.to_ascii_lowercase()),
            "case insensitive executable collision"
        );
        if binary.get("main").and_then(toml::Value::as_bool) == Some(true) {
            assert!(main.replace(path).is_none(), "multiple main executables");
        }
    }
    assert_eq!(main, Some("vmux_desktop"));
    assert_eq!(
        names,
        ["vmux", "vmux_desktop", "vmux_vm", "vmux service"]
            .into_iter()
            .map(String::from)
            .collect()
    );
}

#[test]
#[cfg(target_os = "macos")]
fn mobile_signing_matches_product_identity_and_cleans_up_after_refusal_or_failure() {
    for (matching_profile, signing_failure) in [(true, false), (false, false), (true, true)] {
        let project = Fixture::new();
        project.script(
            "security",
            r#"#!/usr/bin/env python3
import json,os,pathlib,plistlib,sys
args=sys.argv[1:]
with pathlib.Path('security.jsonl').open('a') as output:
    output.write(json.dumps(args)+'\n')
if args[0]=='list-keychains' and '-s' not in args:
    print('"/fixture/login.keychain-db"')
elif args[0]=='cms':
    plistlib.dump({'Entitlements':{'application-identifier':os.environ['FIXTURE_PROFILE_ID']}},sys.stdout.buffer)
elif args[0]=='find-identity':
    print('1) FIXTURE "Fixture Distribution"')
"#,
        );
        project.script(
            "dx",
            r#"#!/usr/bin/env python3
import os,pathlib,plistlib
app=pathlib.Path(os.environ['CARGO_TARGET_DIR'])/'dx/vmux_mobile/release/ios/VmuxMobile.app'
app.mkdir(parents=True,exist_ok=True)
(app/'vmux_mobile').write_text('binary')
(app/'_CodeSignature').mkdir(exist_ok=True)
with (app/'Info.plist').open('wb') as output:
    plistlib.dump({},output)
pathlib.Path('dx-built').write_text('built')
"#,
        );
        project.ios_tools();
        project.script(
            "codesign",
            r#"#!/usr/bin/env python3
import json,os,pathlib,plistlib,sys
args=sys.argv[1:]
if '--entitlements' in args:
    with open(args[args.index('--entitlements')+1],'rb') as source:
        entitlements=plistlib.load(source)
    pathlib.Path('signed.json').write_text(json.dumps({'args':args,'entitlements':entitlements}))
    if os.environ['FIXTURE_SIGN_FAILURE']=='1':
        raise SystemExit(47)
"#,
        );
        project.script(
            "ditto",
            r#"#!/usr/bin/env python3
import pathlib,sys,zipfile
with zipfile.ZipFile(sys.argv[-1],'w') as archive:
    for file in pathlib.Path('Payload').rglob('*'):
        if file.is_file():
            archive.write(file,str(file))
"#,
        );
        std::fs::write(
            project.root.join("custom.entitlements"),
            r#"<?xml version="1.0"?><plist version="1.0"><dict>
<key>get-task-allow</key><false/>
<key>nested</key><dict><key>identity</key><string>$(TeamIdentifierPrefix){{BUNDLE_ID}}</string></dict>
<key>keychain-access-groups</key><array><string>$(AppIdentifierPrefix)$(PRODUCT_BUNDLE_IDENTIFIER)</string><string>{{TEAM_ID}}.{{BUNDLE_ID}}</string></array>
</dict></plist>"#,
        )
        .unwrap();
        let output = project
            .command()
            .args(["internal", "ios-release"])
            .env("VMUX_HOST_NAME", "Atlas & Co")
            .env("VMUX_HOST_NAMESPACE", "org.example.atlas")
            .env(
                "VMUX_HOST_MOBILE_ENTITLEMENTS",
                project.root.join("custom.entitlements"),
            )
            .env("APPLE_TEAM_ID", "FIXTURETEAM")
            .env("APPLE_IOS_SIGNING_IDENTITY", "Fixture Distribution")
            .env("APPLE_IOS_CERTIFICATE", "QUJD")
            .env("APPLE_IOS_CERTIFICATE_PASSWORD", "fixture-password")
            .env("APPLE_IOS_PROVISIONING_PROFILE", "QUJD")
            .env("DX_BIN", project.root.join("bin/dx"))
            .env("VMUX_IOS_UPLOAD", "0")
            .env(
                "FIXTURE_PROFILE_ID",
                if matching_profile {
                    "FIXTURETEAM.org.example.atlas.mobile"
                } else {
                    "FIXTURETEAM.ai.vmux.mobile"
                },
            )
            .env(
                "FIXTURE_SIGN_FAILURE",
                if signing_failure { "1" } else { "0" },
            )
            .output()
            .unwrap();
        assert_eq!(
            output.status.success(),
            matching_profile && !signing_failure,
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        assert_eq!(project.root.join("dx-built").exists(), matching_profile);
        assert_eq!(project.root.join("signed.json").exists(), matching_profile);
        let verification = project.native("python3").arg("-c").arg(r#"
import json,pathlib,sys,zipfile,plistlib
root=pathlib.Path(sys.argv[1]); target=pathlib.Path(sys.argv[2]); signed=sys.argv[3]=='true'; successful=sys.argv[4]=='true'
calls=[json.loads(line) for line in (root/'security.jsonl').read_text().splitlines()]
created=next(args[-1] for args in calls if args[0]=='create-keychain')
assert any(args==['delete-keychain',created] for args in calls)
assert calls[-2]==['list-keychains','-d','user','-s','/fixture/login.keychain-db']
assert not pathlib.Path(created).parent.exists()
if signed:
    sign=json.loads((root/'signed.json').read_text())
    identity='FIXTURETEAM.org.example.atlas.mobile'
    assert sign['entitlements']['application-identifier']==identity
    assert sign['entitlements']['com.apple.developer.team-identifier']=='FIXTURETEAM'
    assert sign['entitlements']['keychain-access-groups']==[identity,identity]
    assert sign['entitlements']['get-task-allow'] is False
    assert sign['entitlements']['nested']['identity']==identity
    assert '--keychain' in sign['args'] and created in sign['args']
archives=list((target/'dx/vmux_mobile/release/ios/ipa').glob('*.ipa'))
assert len(archives)==int(successful)
if successful:
    assert archives[0].name.startswith('Atlas & Co_')
    with zipfile.ZipFile(archives[0]) as archive:
        info=plistlib.loads(archive.read('Payload/VmuxMobile.app/Info.plist'))
        assert info['CFBundleIdentifier']=='org.example.atlas.mobile'
        assert info['CFBundleDisplayName']=='Atlas & Co'
"#).arg(&project.root).arg(&project.target).arg(matching_profile.to_string()).arg((matching_profile && !signing_failure).to_string()).output().unwrap();
        assert!(
            verification.status.success(),
            "{}",
            String::from_utf8_lossy(&verification.stderr)
        );
    }
}

#[test]
#[cfg(target_os = "macos")]
fn mobile_resource_projection_uses_selected_identity_and_assets_without_changing_templates() {
    for custom in [false, true] {
        let project = Fixture::new();
        project.ios_tools();
        let app = project.root.join("input.app");
        std::fs::create_dir(&app).unwrap();
        std::fs::write(app.join("vmux_mobile"), "fixture mobile binary").unwrap();
        std::fs::copy(
            project.root.join("packaging/ios/Info.plist"),
            app.join("Info.plist"),
        )
        .unwrap();
        let original_icon = std::fs::read(
            project
                .root
                .join("packaging/ios/Assets.xcassets/AppIcon.appiconset/AppIcon-1024.png"),
        )
        .unwrap();
        let icon = project.root.join("custom-icon.png");
        let output = project.native("python3").arg("-c").arg(r#"
import pathlib,struct,sys,zlib
def chunk(kind,data):
    return struct.pack('>I',len(data))+kind+data+struct.pack('>I',zlib.crc32(kind+data))
row=b'\0'+bytes([240,80,20,255])*1024
png=b'\x89PNG\r\n\x1a\n'+chunk(b'IHDR',struct.pack('>2I5B',1024,1024,8,6,0,0,0))+chunk(b'IDAT',zlib.compress(row*1024))+chunk(b'IEND',b'')
pathlib.Path(sys.argv[1]).write_bytes(png)
"#).arg(&icon).output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let name = if custom { "Atlas \"Lab\" & Co" } else { "Vmux" };
        let namespace = if custom {
            "org.example.atlas"
        } else {
            "ai.vmux"
        };
        let selected_icon = if custom {
            icon
        } else {
            project
                .root
                .join("packaging/ios/Assets.xcassets/AppIcon.appiconset/AppIcon-1024.png")
        };
        let launch = project.root.join("selected.storyboard");
        let privacy = project.root.join("selected.xcprivacy");
        let template = project.root.join("selected.plist");
        std::fs::write(&launch, "selected launch screen").unwrap();
        std::fs::write(&privacy, "selected privacy manifest").unwrap();
        let mut selected =
            plist::Value::from_file(project.root.join("packaging/ios/Info.plist")).unwrap();
        selected
            .as_dictionary_mut()
            .unwrap()
            .insert("SelectedTemplate".into(), "selected template".into());
        selected.to_file_xml(&template).unwrap();
        let mut command = project.command();
        if custom {
            command
                .env("VMUX_HOST_MOBILE_LAUNCH", &launch)
                .env("VMUX_HOST_MOBILE_PRIVACY", &privacy)
                .env("VMUX_HOST_MOBILE_PLIST", &template);
        }
        let output = command
            .args(["internal", "ios-resources"])
            .env("VMUX_IOS_APP_BUNDLE", &app)
            .env("VMUX_HOST_NAME", name)
            .env("VMUX_HOST_NAMESPACE", namespace)
            .env("VMUX_HOST_MOBILE_ICON", &selected_icon)
            .env("VMUX_IOS_BUILD_NUMBER", "19")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let layout = project
            .command()
            .args(["internal", "ios-verify"])
            .env("VMUX_IOS_APP_BUNDLE", &app)
            .env("VMUX_HOST_NAME", name)
            .env("VMUX_HOST_NAMESPACE", namespace)
            .env("VMUX_HOST_MOBILE_ICON", &selected_icon)
            .output()
            .unwrap();
        assert!(
            layout.status.success(),
            "{}",
            String::from_utf8_lossy(&layout.stderr)
        );
        assert_eq!(
            std::fs::read(app.join("Assets.car")).unwrap(),
            std::fs::read(&selected_icon).unwrap()
        );
        assert_eq!(
            std::fs::read(
                project
                    .root
                    .join("packaging/ios/Assets.xcassets/AppIcon.appiconset/AppIcon-1024.png")
            )
            .unwrap(),
            original_icon
        );
        if custom {
            assert_eq!(
                std::fs::read(app.join("LaunchScreen.storyboardc")).unwrap(),
                std::fs::read(&launch).unwrap()
            );
            assert_eq!(
                std::fs::read(app.join("PrivacyInfo.xcprivacy")).unwrap(),
                std::fs::read(&privacy).unwrap()
            );
            let info = plist::Value::from_file(app.join("Info.plist")).unwrap();
            assert_eq!(
                info.as_dictionary().unwrap()["SelectedTemplate"].as_string(),
                Some("selected template")
            );
        }
        let output = project
            .native("python3")
            .arg("-c")
            .arg(
                r#"
import pathlib,plistlib,sys
app=pathlib.Path(sys.argv[1]); name=sys.argv[2]; identifier=sys.argv[3]+'.mobile'
with (app/'Info.plist').open('rb') as source: info=plistlib.load(source)
assert info['CFBundleIdentifier']==identifier
assert info['CFBundleName']==name and info['CFBundleDisplayName']==name
assert info['CFBundleVersion']=='19'
assert info['CFBundleURLTypes'][0]['CFBundleURLName']==identifier
assert info['DTPlatformName']=='iphoneos'
assert (app/'PrivacyInfo.xcprivacy').is_file()
assert (app/'LaunchScreen.storyboardc').is_file()
"#,
            )
            .arg(&app)
            .arg(name)
            .arg(namespace)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}
