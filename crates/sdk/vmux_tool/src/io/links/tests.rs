use std::time::{Duration, Instant};

use vmux_job::CancelToken;

use super::*;

fn run_job<In: EcsComponent, Out: EcsComponent>(input: In) -> Out {
    let mut app = App::new();
    app.add_plugins((
        bevy::app::TaskPoolPlugin::default(),
        vmux_job::JobsPlugin,
        LinksIoPlugin,
    ));
    let entity = app
        .world_mut()
        .spawn((
            vmux_ecs::OperationBundle::try_new("test.link")
                .unwrap()
                .running(),
            vmux_ecs::OperationRetained,
            input,
        ))
        .id();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        app.update();
        if let Some(outcome) = app.world_mut().entity_mut(entity).take::<Out>() {
            return outcome;
        }
        assert!(Instant::now() < deadline, "link job did not finish");
        std::thread::sleep(Duration::from_millis(1));
    }
}

fn run_cleanup_path(input: CleanupPath) -> Result<PathChanged, String> {
    run_job::<CleanupPath, CleanupPathOutcome>(input).0
}

fn run_link_path(input: LinkPath, _cancel: &CancelToken) -> Result<PathChanged, String> {
    run_job::<LinkPath, LinkPathOutcome>(input).0
}

fn run_unlink_path(input: UnlinkPath, _cancel: &CancelToken) -> Result<PathChanged, String> {
    run_job::<UnlinkPath, UnlinkPathOutcome>(input).0
}

#[test]
fn isolated_link_sources_refuse_package_and_ancestor_symlinks_and_late_replacement() {
    for kind in ["package", "ancestor", "late", "missing"] {
        let directory = tempfile::tempdir().unwrap();
        let copied = directory.path().join("copied");
        let packages = copied.join("config/tools/dotfiles");
        let package = packages.join("shell");
        let live = directory.path().join("live/shell");
        std::fs::create_dir_all(&live).unwrap();
        std::fs::create_dir_all(copied.join("home")).unwrap();
        std::fs::write(live.join(".shell"), b"live content").unwrap();
        if kind == "ancestor" {
            std::fs::create_dir_all(packages.parent().unwrap()).unwrap();
            std::os::unix::fs::symlink(live.parent().unwrap(), &packages).unwrap();
        } else if kind == "package" {
            std::fs::create_dir_all(&packages).unwrap();
            std::os::unix::fs::symlink(&live, &package).unwrap();
        } else {
            std::fs::create_dir_all(&package).unwrap();
            std::fs::write(package.join(".shell"), b"copied content").unwrap();
        }
        let source = package.join(".shell");
        let target = copied.join("home/.shell");
        let request = LinkPath {
            source: source.clone(),
            source_may_be_missing: false,
            target: target.clone(),
            boundary: Some(copied),
            receipt: PathReceipt::default(),
        };
        if kind == "late" {
            std::fs::rename(&package, packages.join("retained-shell")).unwrap();
            std::os::unix::fs::symlink(&live, &package).unwrap();
        } else if kind == "missing" {
            let retained = directory.path().join("retained-packages");
            std::fs::rename(&packages, retained).unwrap();
            let empty = directory.path().join("empty-live");
            std::fs::create_dir(&empty).unwrap();
            std::os::unix::fs::symlink(empty, &packages).unwrap();
        }
        assert!(
            run_link_path(request, &CancelToken::none()).is_err(),
            "{kind}"
        );
        assert!(target.symlink_metadata().is_err());
        assert_eq!(std::fs::read(live.join(".shell")).unwrap(), b"live content");
        let ordinary = directory.path().join("ordinary/.shell");
        run_link_path(
            LinkPath {
                source,
                source_may_be_missing: false,
                target: ordinary.clone(),
                boundary: None,
                receipt: PathReceipt::default(),
            },
            &CancelToken::none(),
        )
        .unwrap();
        if kind == "missing" {
            assert!(
                ordinary
                    .symlink_metadata()
                    .unwrap()
                    .file_type()
                    .is_symlink()
            );
        } else {
            assert_eq!(std::fs::read(ordinary).unwrap(), b"live content");
        }
    }
}

#[test]
fn isolated_unlink_and_restoration_keep_the_owned_link_when_its_source_vanished() {
    let directory = tempfile::tempdir().unwrap();
    let copied = directory.path().join("copied");
    let package = copied.join("packages/shell");
    let source = package.join("file");
    let target = copied.join("home/file");
    std::fs::create_dir_all(&package).unwrap();
    std::fs::write(&source, b"copied").unwrap();
    let receipt = PathReceipt::default();
    run_link_path(
        LinkPath {
            source: source.clone(),
            source_may_be_missing: false,
            target: target.clone(),
            boundary: Some(copied.clone()),
            receipt: receipt.clone(),
        },
        &CancelToken::none(),
    )
    .unwrap();
    std::fs::remove_file(&source).unwrap();
    std::fs::remove_dir(&package).unwrap();
    let removal = PathReceipt::default();
    assert!(
        run_unlink_path(
            UnlinkPath {
                source: source.clone(),
                target: target.clone(),
                boundary: Some(copied.clone()),
                receipt: removal.clone()
            },
            &CancelToken::none(),
        )
        .unwrap()
        .0
    );
    run_cleanup_path(CleanupPath { receipt: removal }).unwrap();
    let restore = PathReceipt::default();
    run_link_path(
        LinkPath {
            source: source.clone(),
            source_may_be_missing: true,
            target: target.clone(),
            boundary: Some(copied.clone()),
            receipt: restore.clone(),
        },
        &CancelToken::none(),
    )
    .unwrap();
    let relative = std::fs::read_link(&target).unwrap();
    assert_eq!(
        vmux_path::PathIdentity::lexical(target.parent().unwrap().join(relative)),
        vmux_path::PathIdentity::lexical(&source)
    );
    let empty = directory.path().join("foreign-empty");
    std::fs::create_dir(&empty).unwrap();
    std::fs::remove_file(&target).unwrap();
    std::fs::remove_dir(copied.join("packages")).unwrap();
    std::os::unix::fs::symlink(empty, copied.join("packages")).unwrap();
    assert!(
        run_link_path(
            LinkPath {
                source,
                source_may_be_missing: true,
                target: target.clone(),
                boundary: Some(copied),
                receipt: PathReceipt::default()
            },
            &CancelToken::none(),
        )
        .is_err()
    );
    assert!(target.symlink_metadata().is_err());
}

#[test]
fn isolated_missing_source_restoration_resolves_dangling_symlink_destinations() {
    for kind in ["external", "internal", "cycle"] {
        let directory = tempfile::tempdir().unwrap();
        let copied = directory.path().join("copied");
        std::fs::create_dir_all(copied.join("home")).unwrap();
        let packages = copied.join("packages");
        let destination = match kind {
            "external" => directory.path().join("external-absent"),
            "internal" => copied.join("absent"),
            "cycle" => packages.clone(),
            _ => unreachable!(),
        };
        std::os::unix::fs::symlink(&destination, &packages).unwrap();
        let target = copied.join("home/file");
        let result = run_link_path(
            LinkPath {
                source: packages.join("shell/file"),
                source_may_be_missing: true,
                target: target.clone(),
                boundary: Some(copied),
                receipt: PathReceipt::default(),
            },
            &CancelToken::none(),
        );
        if kind == "internal" {
            result.unwrap();
            assert_eq!(
                vmux_path::PathIdentity::lexical(
                    target
                        .parent()
                        .unwrap()
                        .join(std::fs::read_link(&target).unwrap())
                ),
                vmux_path::PathIdentity::lexical(destination.join("shell/file"))
            );
        } else {
            assert!(result.is_err(), "{kind}");
            assert!(target.symlink_metadata().is_err(), "{kind}");
            if kind == "external" {
                std::fs::create_dir_all(destination.join("shell")).unwrap();
                std::fs::write(destination.join("shell/file"), b"live").unwrap();
                assert!(target.symlink_metadata().is_err());
            }
        }
    }
}

#[test]
fn private_directory_drop_defers_native_removal_until_cleanup_acknowledges_it() {
    let directory = tempfile::tempdir().unwrap();
    let parent = NativeDirectory::open(directory.path()).unwrap();
    let receipt = PathReceipt::default();
    let slot = PathReceiptOps(&receipt).private(parent).unwrap();
    let path = slot.directory.location().unwrap();
    drop(slot);
    assert!(path.is_dir());
    assert!(PathReceiptOps(&receipt).pending());
    run_cleanup_path(CleanupPath {
        receipt: receipt.clone(),
    })
    .unwrap();
    assert!(!path.exists());
    assert!(!PathReceiptOps(&receipt).pending());
}

#[test]
fn failed_private_cleanup_retains_foreign_content_and_recovers_without_losing_ownership() {
    let directory = tempfile::tempdir().unwrap();
    let parent = NativeDirectory::open(directory.path()).unwrap();
    let receipt = PathReceipt::default();
    let slot = PathReceiptOps(&receipt).private(parent).unwrap();
    let path = slot.directory.location().unwrap();
    std::fs::write(path.join("sentinel"), b"foreign content").unwrap();
    drop(slot);
    assert!(
        run_cleanup_path(CleanupPath {
            receipt: receipt.clone()
        })
        .is_err()
    );
    assert!(PathReceiptOps(&receipt).pending());
    assert_eq!(
        std::fs::read(path.join("sentinel")).unwrap(),
        b"foreign content"
    );
    std::fs::remove_file(path.join("sentinel")).unwrap();
    run_cleanup_path(CleanupPath {
        receipt: receipt.clone(),
    })
    .unwrap();
    assert!(!path.exists());
    assert!(!PathReceiptOps(&receipt).pending());
}

#[test]
fn failed_private_directory_open_retains_an_unverified_remnant_and_preserves_replacement() {
    if std::env::var_os("VMUX_LINK_DESCRIPTOR_PRESSURE_CHILD").is_none() {
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "io::links::tests::failed_private_directory_open_retains_an_unverified_remnant_and_preserves_replacement",
                "--test-threads=1",
            ])
            .env("VMUX_LINK_DESCRIPTOR_PRESSURE_CHILD", "1")
            .status()
            .unwrap();
        assert!(status.success());
        return;
    }
    let directory = tempfile::tempdir().unwrap();
    let parent = NativeDirectory::open(directory.path()).unwrap();
    let receipt = PathReceipt::default();
    let mut previous = libc::rlimit {
        rlim_cur: 0,
        rlim_max: 0,
    };
    assert_eq!(
        unsafe { libc::getrlimit(libc::RLIMIT_NOFILE, &mut previous) },
        0
    );
    let limited = libc::rlimit {
        rlim_cur: previous.rlim_cur.min(64),
        rlim_max: previous.rlim_max,
    };
    assert_eq!(unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &limited) }, 0);
    let mut files = Vec::new();
    let mut exhausted = false;
    for _ in 0..256 {
        match std::fs::File::open("/dev/null") {
            Ok(file) => files.push(file),
            Err(error) => {
                exhausted = error.raw_os_error() == Some(libc::EMFILE);
                break;
            }
        }
    }
    let result = PathReceiptOps(&receipt).private(parent);
    drop(files);
    assert_eq!(
        unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &previous) },
        0
    );
    assert!(exhausted);
    assert!(result.is_err());
    assert!(PathReceiptOps(&receipt).pending());
    let entries: Vec<_> = std::fs::read_dir(directory.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(entries.len(), 1);
    let retained = directory.path().join("explicit-disposition");
    std::fs::rename(&entries[0], &retained).unwrap();
    std::fs::create_dir(&entries[0]).unwrap();
    std::fs::write(entries[0].join("sentinel"), b"foreign replacement").unwrap();
    assert!(
        run_cleanup_path(CleanupPath {
            receipt: receipt.clone()
        })
        .is_err()
    );
    assert_eq!(
        std::fs::read(entries[0].join("sentinel")).unwrap(),
        b"foreign replacement"
    );
    assert!(PathReceiptOps(&receipt).pending());
    std::fs::remove_file(entries[0].join("sentinel")).unwrap();
    std::fs::remove_dir(&entries[0]).unwrap();
    assert!(
        run_cleanup_path(CleanupPath {
            receipt: receipt.clone()
        })
        .is_ok()
    );
    assert!(!PathReceiptOps(&receipt).pending());
    assert!(retained.is_dir());
}

struct Fixture {
    directory: tempfile::TempDir,
    source: PathBuf,
    target: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source");
        std::fs::write(&source, b"managed input").unwrap();
        let target = directory.path().join("home/.config/editor");
        Self {
            directory,
            source,
            target,
        }
    }

    fn link(&self) -> LinkPath {
        LinkPath {
            source_may_be_missing: false,
            source: self.source.clone(),
            target: self.target.clone(),
            boundary: Some(self.directory.path().to_path_buf()),
            receipt: PathReceipt::default(),
        }
    }

    fn unlink(&self) -> UnlinkPath {
        UnlinkPath {
            source: self.source.clone(),
            target: self.target.clone(),
            boundary: Some(self.directory.path().to_path_buf()),
            receipt: PathReceipt::default(),
        }
    }
}

#[test]
fn rooted_link_is_idempotent_and_unlink_removes_only_the_owned_link() {
    let fixture = Fixture::new();
    let link = fixture.link();
    let receipt = link.receipt.clone();
    assert!(run_link_path(link, &CancelToken::none()).unwrap().0);
    assert_eq!(std::fs::read(&fixture.target).unwrap(), b"managed input");
    assert!(
        !run_link_path(fixture.link(), &CancelToken::none())
            .unwrap()
            .0
    );
    let unlink = fixture.unlink();
    let removal = unlink.receipt.clone();
    assert!(run_unlink_path(unlink, &CancelToken::none()).unwrap().0);
    run_cleanup_path(CleanupPath { receipt: removal }).unwrap();
    run_cleanup_path(CleanupPath { receipt }).unwrap();
    assert!(!fixture.target.parent().unwrap().exists());
}

#[test]
fn copied_parent_symlink_cannot_redirect_link_or_unlink_to_live_files() {
    let fixture = Fixture::new();
    let outside = tempfile::tempdir().unwrap();
    std::fs::create_dir(fixture.directory.path().join("home")).unwrap();
    std::os::unix::fs::symlink(
        outside.path(),
        fixture.directory.path().join("home/.config"),
    )
    .unwrap();
    assert!(run_link_path(fixture.link(), &CancelToken::none()).is_err());
    assert!(!outside.path().join("editor").exists());
    std::os::unix::fs::symlink(&fixture.source, outside.path().join("editor")).unwrap();
    assert!(run_unlink_path(fixture.unlink(), &CancelToken::none()).is_err());
    assert_eq!(
        std::fs::read(outside.path().join("editor")).unwrap(),
        b"managed input"
    );
}

#[test]
fn replacement_between_identity_capture_and_native_take_is_restored_without_deletion() {
    let fixture = Fixture::new();
    let link = fixture.link();
    let receipt = link.receipt.clone();
    run_link_path(link, &CancelToken::none()).unwrap();
    PathReceiptOps(&receipt).commit();
    let unlink = fixture.unlink();
    let pair = LinkPaths::new(
        unlink.source.clone(),
        unlink.target.clone(),
        unlink.boundary.clone(),
    )
    .unwrap();
    let parent = pair
        .parent(false, &unlink.receipt, &CancelToken::none())
        .unwrap();
    let name = pair.name().unwrap();
    let original = parent.entry(&name).unwrap();
    std::fs::remove_file(&fixture.target).unwrap();
    std::fs::write(&fixture.target, b"foreign replacement").unwrap();
    assert!(
        !DisplacedEntry::remove_verified(
            &unlink.receipt,
            &pair,
            parent,
            name,
            original,
            &CancelToken::none()
        )
        .unwrap()
        .0
    );
    assert_eq!(
        std::fs::read(&fixture.target).unwrap(),
        b"foreign replacement"
    );
}

#[test]
fn interrupted_parent_creation_cleans_owned_empty_directories_and_keeps_foreign_content() {
    for populated in [false, true] {
        let fixture = Fixture::new();
        let receipt = PathReceipt::default();
        let pair = LinkPaths::new(
            fixture.source.clone(),
            fixture.target.clone(),
            Some(fixture.directory.path().to_path_buf()),
        )
        .unwrap();
        let parent = pair.parent(true, &receipt, &CancelToken::none()).unwrap();
        if populated {
            std::fs::write(
                fixture.target.parent().unwrap().join("foreign"),
                b"preserve",
            )
            .unwrap();
        }
        drop(parent);
        run_cleanup_path(CleanupPath { receipt }).unwrap();
        if populated {
            assert_eq!(
                std::fs::read(fixture.target.parent().unwrap().join("foreign")).unwrap(),
                b"preserve"
            );
        } else {
            assert!(!fixture.directory.path().join("home").exists());
        }
    }
}

#[test]
fn blocked_foreign_restore_retains_both_entries_and_recovers_after_the_obstruction_is_removed() {
    let fixture = Fixture::new();
    let receipt = PathReceipt::default();
    let pair = LinkPaths::new(
        fixture.source.clone(),
        fixture.target.clone(),
        Some(fixture.directory.path().to_path_buf()),
    )
    .unwrap();
    let parent = pair.parent(true, &receipt, &CancelToken::none()).unwrap();
    std::fs::write(&fixture.target, b"first foreign").unwrap();
    let slot = PathReceiptOps(&receipt).private(parent.clone()).unwrap();
    let holder = std::ffi::OsString::from("entry");
    parent
        .move_exclusive(&pair.name().unwrap(), &slot.directory, &holder)
        .unwrap();
    std::fs::write(&fixture.target, b"second foreign").unwrap();
    let entry = DisplacedEntry {
        parent,
        name: pair.name().unwrap(),
        slot,
        holder,
    };
    let retained = entry.slot.directory.location().unwrap().join("entry");
    assert!(entry.restore().is_err());
    PathReceiptOps(&receipt).displaced(entry);
    assert!(
        run_cleanup_path(CleanupPath {
            receipt: receipt.clone()
        })
        .is_err()
    );
    assert_eq!(std::fs::read(&retained).unwrap(), b"first foreign");
    assert_eq!(std::fs::read(&fixture.target).unwrap(), b"second foreign");
    std::fs::remove_file(&fixture.target).unwrap();
    PathReceiptOps(&receipt).commit();
    run_cleanup_path(CleanupPath { receipt }).unwrap();
    assert_eq!(std::fs::read(&fixture.target).unwrap(), b"first foreign");
    assert!(!retained.exists());
}
