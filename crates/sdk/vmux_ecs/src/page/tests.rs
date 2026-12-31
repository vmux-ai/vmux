use std::env;
#[cfg(unix)]
use std::ffi::CString;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs as unix_fs;
use std::path::{Path, PathBuf};
use std::process;

#[cfg(unix)]
use bevy_asset::io::embedded::EmbeddedAssetRegistry;
#[cfg(unix)]
use bevy_ecs::prelude::Command;
use bevy_ecs::{prelude::World, system::RunSystemOnce};

use super::*;
use crate::channel::wire::{
    BuiltinIcon, CanonicalRouteUrl, PageIcon, RouteMatch, RouteSpecificity,
};

mod page_ready_tests {
    use rkyv::rancor::Error;

    use super::super::*;

    #[test]
    fn page_ready_self_rkyv_roundtrip() {
        let original = PageReady {};
        let bytes = rkyv::to_bytes::<Error>(&original).expect("ser");
        println!("PageReady self archive byte length: {}", bytes.len());
        let _decoded = rkyv::from_bytes::<PageReady, Error>(&bytes).expect("self decode");
    }
}

#[test]
fn page_manifest_canonicalizes_its_url() {
    let manifest = PageManifest {
        route: "vmux://settings/",
        url: "vmux://settings/",
        asset_host: "settings",
        owns_subtree: false,
        title: "Settings",
        title_message_id: Some("settings-title"),
        replaces_command: None,
        keywords: &["preferences"],
        icon: Some(BuiltinIcon::Settings),
        command_bar: true,
        startup: false,
        reports_title: false,
        placement: PagePlacement::DEFAULT,
    };
    assert_eq!(
        CanonicalRouteUrl::from(manifest.url)
            .0
            .unwrap_or_else(|| manifest.url.to_string()),
        "vmux://settings/"
    );
}

#[test]
fn page_manifest_answers_for_its_url_subtree() {
    let manifest = PageManifest {
        route: "vmux://simulator/",
        url: "vmux://simulator/",
        asset_host: "simulator",
        owns_subtree: true,
        title: "Simulator",
        title_message_id: None,
        replaces_command: None,
        keywords: &[],
        icon: Some(BuiltinIcon::Smartphone),
        command_bar: true,
        startup: false,
        reports_title: false,
        placement: PagePlacement::DEFAULT,
    };

    assert!(
        RouteSpecificity::from(RouteMatch {
            pattern_url: manifest.url,
            owns_subtree: manifest.owns_subtree,
            candidate: "vmux://simulator/",
        })
        .0
        .is_some()
    );
    assert!(
        RouteSpecificity::from(RouteMatch {
            pattern_url: manifest.url,
            owns_subtree: manifest.owns_subtree,
            candidate: "vmux://simulator/ios/27.0/iPhone%2017%20Pro",
        })
        .0
        .is_some()
    );
    assert!(
        RouteSpecificity::from(RouteMatch {
            pattern_url: manifest.url,
            owns_subtree: manifest.owns_subtree,
            candidate: "vmux://simulators/",
        })
        .0
        .is_none()
    );
    assert!(
        RouteSpecificity::from(RouteMatch {
            pattern_url: manifest.url,
            owns_subtree: manifest.owns_subtree,
            candidate: "https://simulator/",
        })
        .0
        .is_none()
    );
    assert_eq!(
        crate::page::PageManifestMetadata::from((&manifest, "vmux://simulator/ios/27.0"))
            .0
            .icon,
        PageIcon::Builtin(BuiltinIcon::Smartphone)
    );
}

#[test]
fn hosted_subtree_registration_exposes_the_same_routes_to_page_metadata() {
    let mut app = App::new();
    let manifest = PageManifest {
        route: "vmux://tools/",
        url: "vmux://tools/",
        asset_host: "tools",
        owns_subtree: false,
        title: "Tools",
        title_message_id: None,
        replaces_command: None,
        keywords: &[],
        icon: None,
        command_bar: true,
        startup: false,
        reports_title: false,
        placement: PagePlacement::DEFAULT,
    };
    app.add_plugins(
        crate::page::PageManifestPlugin::new(manifest)
            .hosted(HostedPage::subtree("vmux://tools/", "Tools")),
    );
    let mut pages = app.world_mut().query::<(&PageManifest, &HostedPage)>();
    let (metadata, hosted) = pages.single(app.world()).unwrap();

    for url in [
        "vmux://tools/extensions",
        "vmux://tools/lsp",
        "vmux://tools/mcp",
    ] {
        assert!(
            RouteSpecificity::from(RouteMatch {
                pattern_url: hosted.url,
                owns_subtree: hosted.owns_subtree,
                candidate: url,
            })
            .0
            .is_some()
        );
        assert!(
            RouteSpecificity::from(RouteMatch {
                pattern_url: metadata.url,
                owns_subtree: metadata.owns_subtree,
                candidate: url,
            })
            .0
            .is_some()
        );
    }
}

#[test]
fn metadata_catalog_preserves_the_registered_page_icon() {
    let mut world = World::new();
    world.spawn(PageManifest {
        route: "vmux://simulator/",
        url: "vmux://simulator/",
        asset_host: "simulator",
        owns_subtree: true,
        title: "Simulator",
        title_message_id: None,
        replaces_command: None,
        keywords: &[],
        icon: Some(BuiltinIcon::Smartphone),
        command_bar: true,
        startup: false,
        reports_title: false,
        placement: PagePlacement::DEFAULT,
    });

    let metadata = world
        .run_system_once(|manifests: Query<&PageManifest>| {
            PageManifestMetadata::from((manifests.iter(), "vmux://simulator/ios/27.0", "Fallback"))
                .0
        })
        .unwrap();

    assert_eq!(metadata.title, "Simulator");
    assert_eq!(metadata.icon, PageIcon::Builtin(BuiltinIcon::Smartphone));
}

#[test]
fn metadata_catalog_resolves_a_route_with_a_different_manifest_url() {
    let mut world = World::new();
    world.spawn(PageManifest {
        route: "git://",
        url: "vmux://git/",
        asset_host: "git",
        owns_subtree: true,
        title: "Git",
        title_message_id: None,
        replaces_command: None,
        keywords: &[],
        icon: Some(BuiltinIcon::GitBranch),
        command_bar: true,
        startup: false,
        reports_title: false,
        placement: PagePlacement::DEFAULT,
    });

    let metadata = world
        .run_system_once(|manifests: Query<&PageManifest>| {
            PageManifestMetadata::from((manifests.iter(), "git://Users/me/repository", "Fallback"))
                .0
        })
        .unwrap();

    assert_eq!(metadata.title, "Git");
    assert_eq!(metadata.icon, PageIcon::Builtin(BuiltinIcon::GitBranch));
}

#[test]
fn scheme_page_answers_for_every_path_in_that_scheme() {
    let hosted = HostedPage::subtree("git://", "Git");

    assert!(
        RouteSpecificity::from(RouteMatch {
            pattern_url: hosted.url,
            owns_subtree: hosted.owns_subtree,
            candidate: "git://Users/me/repo",
        })
        .0
        .is_some()
    );
    assert!(
        RouteSpecificity::from(RouteMatch {
            pattern_url: hosted.url,
            owns_subtree: hosted.owns_subtree,
            candidate: "git:///Users/me/repo",
        })
        .0
        .is_some()
    );
    assert!(
        RouteSpecificity::from(RouteMatch {
            pattern_url: hosted.url,
            owns_subtree: hosted.owns_subtree,
            candidate: "GIT://Users/me/repo",
        })
        .0
        .is_some()
    );
    assert!(
        RouteSpecificity::from(RouteMatch {
            pattern_url: hosted.url,
            owns_subtree: hosted.owns_subtree,
            candidate: "https://example.com",
        })
        .0
        .is_none()
    );
}

#[test]
fn group_reuse_matches_changed_state_inside_one_feature() {
    let git = PagePlacement {
        group: "git",
        reuse: PageReuse::Group,
        ..PagePlacement::DEFAULT
    };

    assert!(git.reuses("git://", git, "git:///repo?branch=feature"));
    assert!(!git.reuses("git://", PagePlacement::DEFAULT, "https://example.com"));
}

#[test]
fn a_prewarmed_host_answers_for_a_specific_route() {
    let git = PrewarmPage::host("git", "git://", "Git", 1);
    let projects = PrewarmPage::host("projects", "vmux://projects/", "Projects", 1);

    assert!(crate::page::PrewarmMatch::from((&git, "git://Users/me/repository")).0);
    assert!(
        crate::page::PrewarmMatch::from((&projects, "vmux://projects/github.com/vmux-ai/vmux")).0
    );
    assert!(!crate::page::PrewarmMatch::from((&projects, "vmux://sessions/")).0);
}

#[test]
fn an_exact_prewarm_does_not_claim_descendant_routes() {
    let sessions = PrewarmPage::exact("vmux://sessions/", "Sessions", 1);

    assert!(crate::page::PrewarmMatch::from((&sessions, "vmux://sessions/")).0);
    assert!(!crate::page::PrewarmMatch::from((&sessions, "vmux://sessions/session-1")).0);
    assert!(!crate::page::PrewarmMatch::from((&sessions, "vmux://sessions/session-1")).0);
}

#[test]
fn packaged_page_root_uses_resources_webview_host_dir() {
    let root = env::temp_dir().join(format!("vmux-webview-app-test-{}", process::id()));
    let host_dir = root.join("webview-apps").join("terminal");
    fs::create_dir_all(&host_dir).unwrap();

    let found = assets::EmbedPageAssets::packaged_root(Some(&root), "terminal");

    let _ = fs::remove_dir_all(&root);
    assert_eq!(found, Some(host_dir));
}

#[test]
fn packaged_page_root_ignores_missing_host_dir() {
    let root = env::temp_dir().join(format!("vmux-webview-app-missing-test-{}", process::id()));
    fs::create_dir_all(&root).unwrap();

    let found = assets::EmbedPageAssets::packaged_root(Some(&root), "terminal");

    let _ = fs::remove_dir_all(&root);
    assert_eq!(found, None);
}

#[test]
fn page_manifest_registers_host() {
    let mut app = App::new();
    let manifest = PageManifest {
        route: "vmux://history/",
        url: "vmux://history/",
        asset_host: "history",
        owns_subtree: false,
        title: "History",
        title_message_id: Some("history-title"),
        replaces_command: Some("browser_open_history"),
        keywords: &["recent", "visited"],
        icon: Some(BuiltinIcon::Clock),
        command_bar: true,
        startup: false,
        reports_title: false,
        placement: PagePlacement::DEFAULT,
    };
    app.add_plugins(
        crate::page::PageManifestPlugin::new(manifest)
            .hosted(HostedPage::page(manifest.url, manifest.title)),
    );
    let mut query = app.world_mut().query::<&PageManifest>();
    let registered_hosts: Vec<_> = query
        .iter(app.world())
        .map(|entry| {
            (
                entry.asset_host,
                crate::page::PageManifestDocument::from(entry).0,
            )
        })
        .collect();

    assert_eq!(registered_hosts.len(), 1);
    assert_eq!(registered_hosts[0].0, "history");
    assert!(registered_hosts[0].1.ends_with("index.html"));
    let mut registration = app.world_mut().query::<(&PageManifest, &HostedPage)>();
    let (registered, hosted) = registration.single(app.world()).unwrap();
    assert_eq!(*registered, manifest);
    assert_eq!(*hosted, HostedPage::page(manifest.url, manifest.title));
}

#[test]
fn registered_hosts_fall_back_to_the_stylesheet_bundle() {
    let manifest = PageManifest {
        route: "vmux://history/",
        url: "vmux://history/",
        asset_host: "history",
        owns_subtree: false,
        title: "History",
        title_message_id: Some("history-title"),
        replaces_command: Some("browser_open_history"),
        keywords: &["recent", "visited"],
        icon: Some(BuiltinIcon::Clock),
        command_bar: true,
        startup: false,
        reports_title: false,
        placement: PagePlacement::DEFAULT,
    };

    assert_eq!(
        assets::EmbedPageAssets::page_root(&manifest, None),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../vmux_ui/dist")
    );
}

#[test]
fn packaged_page_root_falls_back_to_shared_webview_dist() {
    let root = env::temp_dir().join(format!("vmux-webview-app-shared-test-{}", process::id()));
    let shared = root.join("webview-apps").join("_shared");
    fs::create_dir_all(&shared).unwrap();

    let found = assets::EmbedPageAssets::packaged_root(Some(&root), "history");

    let _ = fs::remove_dir_all(&root);
    assert_eq!(found, Some(shared));
}

#[test]
fn macos_resources_dir_resolves_from_bundle_executable() {
    let exe = Path::new("/Applications/Vmux.app/Contents/MacOS/Vmux");

    let resources = assets::EmbedPageAssets::resources_from_exe(exe);

    assert_eq!(
        resources,
        Some(PathBuf::from("/Applications/Vmux.app/Contents/Resources"))
    );
}

#[cfg(unix)]
#[test]
fn embed_skips_symlink_loops_external_symlinks_and_fifos() {
    let dir = tempfile::tempdir().unwrap();
    let outside = tempfile::tempdir().unwrap();
    let secret = outside.path().join("secret.txt");
    fs::write(&secret, b"secret").unwrap();
    fs::write(dir.path().join("index.html"), b"<html>ok</html>").unwrap();
    unix_fs::symlink(dir.path(), dir.path().join("loop")).unwrap();
    unix_fs::symlink(&secret, dir.path().join("leak.txt")).unwrap();
    let fifo = dir.path().join("pipe.txt");
    let cname = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);

    let mut world = World::new();
    world.insert_resource(EmbeddedAssetRegistry::default());
    Command::apply(
        assets::EmbedPageAssets {
            asset_host: "test",
            root: dir.path().to_path_buf(),
        },
        &mut world,
    );
}
