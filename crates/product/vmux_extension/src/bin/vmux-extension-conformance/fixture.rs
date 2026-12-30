use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use vmux_extension::filesystem::{FileStore, SourceDigest, SourceDir, WriteIndex};
use vmux_extension::manifest::ResolvedManifestName;
use vmux_extension::{ExtensionManifest, store};

pub(super) const CONFORMANCE_PROFILE: &str = "extension-conformance";
pub(super) const FIXTURE_PUBLIC_KEY: &[u8] =
    include_bytes!("../../../tests/fixtures/extension_conformance/test_public_key.der");
const FIXTURE_MANIFEST: &str =
    include_str!("../../../tests/fixtures/extension_conformance/manifest.json");
const FIXTURE_BACKGROUND: &str =
    include_str!("../../../tests/fixtures/extension_conformance/background.js");
const FIXTURE_ECHO_HTML: &str =
    include_str!("../../../tests/fixtures/extension_conformance/echo.html");
const FIXTURE_ECHO_SOURCE: &str =
    include_str!("../../../tests/fixtures/extension_conformance/echo.js");
const FIXTURE_CONFIG: &str =
    include_str!("../../../tests/fixtures/extension_conformance/config.js");

pub(super) fn prepare_fixture(
    root: &Path,
    target: &str,
    collector: &str,
) -> Result<PathBuf, String> {
    let extension = root.join("extension");
    fs::create_dir_all(&extension).map_err(|error| error.to_string())?;
    let key = STANDARD.encode(FIXTURE_PUBLIC_KEY);
    fs::write(
        extension.join("manifest.json"),
        FIXTURE_MANIFEST.replace("__VMUX_TEST_PUBLIC_KEY__", &key),
    )
    .map_err(|error| error.to_string())?;
    fs::write(extension.join("background.js"), FIXTURE_BACKGROUND)
        .map_err(|error| error.to_string())?;
    fs::write(extension.join("echo.html"), FIXTURE_ECHO_HTML).map_err(|error| error.to_string())?;
    fs::write(extension.join("echo.js"), FIXTURE_ECHO_SOURCE).map_err(|error| error.to_string())?;
    fs::write(
        extension.join("config.js"),
        FIXTURE_CONFIG
            .replace(
                "\"unset\"",
                &serde_json::to_string(target).map_err(|error| error.to_string())?,
            )
            .replace(
                "\"\"",
                &serde_json::to_string(collector).map_err(|error| error.to_string())?,
            ),
    )
    .map_err(|error| error.to_string())?;
    Ok(extension)
}

pub(super) fn install_vmux_fixture(
    home: &Path,
    extension: &Path,
    extension_id: &str,
    extensions_root: &vmux_extension::Root,
) -> Result<(), String> {
    let root = home.join(&extensions_root.0);
    let manifest_text =
        fs::read_to_string(extension.join("manifest.json")).map_err(|error| error.to_string())?;
    let parsed: ExtensionManifest = manifest_text.parse()?;
    let source = PathBuf::from(SourceDir(&root, extension_id, &parsed.version));
    copy_tree(extension, &source)?;
    let source_hash = String::try_from(SourceDigest(&source))?;
    let mut profile_enabled = BTreeMap::new();
    profile_enabled.insert(CONFORMANCE_PROFILE.into(), true);
    let mut index = store::Index::default();
    let mut approved_grants = BTreeMap::new();
    approved_grants.insert(
        CONFORMANCE_PROFILE.into(),
        store::ExtensionGrants {
            permissions: parsed.permissions.clone(),
            host_permissions: parsed.host_permissions.clone(),
        },
    );
    index.entries.push(store::ExtEntry {
        id: extension_id.into(),
        name: ResolvedManifestName::from((&parsed, extension)).0,
        version: parsed.version,
        popup: parsed.popup,
        icon: parsed.icon,
        enabled: false,
        profile_enabled,
        profile_pinned: Default::default(),
        permissions: parsed.permissions,
        optional_permissions: parsed.optional_permissions,
        host_permissions: parsed.host_permissions,
        optional_host_permissions: parsed.optional_host_permissions,
        approved_grants,
        source_hash,
        public_key_b64: Some(STANDARD.encode(FIXTURE_PUBLIC_KEY)),
    });
    <()>::try_from(WriteIndex(FileStore(&root), &index))
}

fn copy_tree(source: &Path, destination: &Path) -> Result<(), String> {
    fs::create_dir_all(destination).map_err(|error| error.to_string())?;
    for entry in fs::read_dir(source).map_err(|error| error.to_string())? {
        let entry = entry.map_err(|error| error.to_string())?;
        let target = destination.join(entry.file_name());
        if entry.path().is_dir() {
            copy_tree(&entry.path(), &target)?;
        } else {
            fs::copy(entry.path(), target).map_err(|error| error.to_string())?;
        }
    }
    Ok(())
}
