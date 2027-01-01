use std::env;
use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::symlink;
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use vmux_job::CancelToken;

use super::*;
use crate::platform::ExclusiveRenameAt;

fn run_job<In: EcsComponent, Out: EcsComponent>(input: In) -> Out {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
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
        thread::sleep(Duration::from_millis(1));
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
        fs::create_dir_all(&live).unwrap();
        fs::create_dir_all(copied.join("home")).unwrap();
        fs::write(live.join(".shell"), b"live content").unwrap();
        if kind == "ancestor" {
            fs::create_dir_all(packages.parent().unwrap()).unwrap();
            symlink(live.parent().unwrap(), &packages).unwrap();
        } else if kind == "package" {
            fs::create_dir_all(&packages).unwrap();
            symlink(&live, &package).unwrap();
        } else {
            fs::create_dir_all(&package).unwrap();
            fs::write(package.join(".shell"), b"copied content").unwrap();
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
            fs::rename(&package, packages.join("retained-shell")).unwrap();
            symlink(&live, &package).unwrap();
        } else if kind == "missing" {
            let retained = directory.path().join("retained-packages");
            fs::rename(&packages, retained).unwrap();
            let empty = directory.path().join("empty-live");
            fs::create_dir(&empty).unwrap();
            symlink(empty, &packages).unwrap();
        }
        assert!(
            run_link_path(request, &CancelToken::default()).is_err(),
            "{kind}"
        );
        assert!(target.symlink_metadata().is_err());
        assert_eq!(fs::read(live.join(".shell")).unwrap(), b"live content");
        let ordinary = directory.path().join("ordinary/.shell");
        run_link_path(
            LinkPath {
                source,
                source_may_be_missing: false,
                target: ordinary.clone(),
                boundary: None,
                receipt: PathReceipt::default(),
            },
            &CancelToken::default(),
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
            assert_eq!(fs::read(ordinary).unwrap(), b"live content");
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
    fs::create_dir_all(&package).unwrap();
    fs::write(&source, b"copied").unwrap();
    let receipt = PathReceipt::default();
    run_link_path(
        LinkPath {
            source: source.clone(),
            source_may_be_missing: false,
            target: target.clone(),
            boundary: Some(copied.clone()),
            receipt: receipt.clone(),
        },
        &CancelToken::default(),
    )
    .unwrap();
    fs::remove_file(&source).unwrap();
    fs::remove_dir(&package).unwrap();
    let removal = PathReceipt::default();
    assert!(
        run_unlink_path(
            UnlinkPath {
                source: source.clone(),
                target: target.clone(),
                boundary: Some(copied.clone()),
                receipt: removal.clone()
            },
            &CancelToken::default(),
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
        &CancelToken::default(),
    )
    .unwrap();
    let relative = fs::read_link(&target).unwrap();
    assert_eq!(
        vmux_path::PathIdentity::from(vmux_path::LexicalPath(
            (target.parent().unwrap().join(relative)).as_ref()
        )),
        vmux_path::PathIdentity::from(vmux_path::LexicalPath(source.as_ref()))
    );
    let empty = directory.path().join("foreign-empty");
    fs::create_dir(&empty).unwrap();
    fs::remove_file(&target).unwrap();
    fs::remove_dir(copied.join("packages")).unwrap();
    symlink(empty, copied.join("packages")).unwrap();
    assert!(
        run_link_path(
            LinkPath {
                source,
                source_may_be_missing: true,
                target: target.clone(),
                boundary: Some(copied),
                receipt: PathReceipt::default()
            },
            &CancelToken::default(),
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
        fs::create_dir_all(copied.join("home")).unwrap();
        let packages = copied.join("packages");
        let destination = match kind {
            "external" => directory.path().join("external-absent"),
            "internal" => copied.join("absent"),
            "cycle" => packages.clone(),
            _ => unreachable!(),
        };
        symlink(&destination, &packages).unwrap();
        let target = copied.join("home/file");
        let result = run_link_path(
            LinkPath {
                source: packages.join("shell/file"),
                source_may_be_missing: true,
                target: target.clone(),
                boundary: Some(copied),
                receipt: PathReceipt::default(),
            },
            &CancelToken::default(),
        );
        if kind == "internal" {
            result.unwrap();
            assert_eq!(
                vmux_path::PathIdentity::from(vmux_path::LexicalPath(
                    (target
                        .parent()
                        .unwrap()
                        .join(fs::read_link(&target).unwrap()))
                    .as_ref()
                )),
                vmux_path::PathIdentity::from(vmux_path::LexicalPath(
                    (destination.join("shell/file")).as_ref()
                ))
            );
        } else {
            assert!(result.is_err(), "{kind}");
            assert!(target.symlink_metadata().is_err(), "{kind}");
            if kind == "external" {
                fs::create_dir_all(destination.join("shell")).unwrap();
                fs::write(destination.join("shell/file"), b"live").unwrap();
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
    let slot = OwnedDirectory::try_from((&receipt, parent)).unwrap();
    let path = DirectoryLocation::try_from(&*slot.directory.file)
        .unwrap()
        .0;
    drop(slot);
    assert!(path.is_dir());
    assert!(PathReceiptStatus::from(&receipt).pending);
    run_cleanup_path(CleanupPath {
        receipt: receipt.clone(),
    })
    .unwrap();
    assert!(!path.exists());
    assert!(!PathReceiptStatus::from(&receipt).pending);
}

#[test]
fn failed_private_cleanup_retains_foreign_content_and_recovers_without_losing_ownership() {
    let directory = tempfile::tempdir().unwrap();
    let parent = NativeDirectory::open(directory.path()).unwrap();
    let receipt = PathReceipt::default();
    let slot = OwnedDirectory::try_from((&receipt, parent)).unwrap();
    let path = DirectoryLocation::try_from(&*slot.directory.file)
        .unwrap()
        .0;
    fs::write(path.join("sentinel"), b"foreign content").unwrap();
    drop(slot);
    assert!(
        run_cleanup_path(CleanupPath {
            receipt: receipt.clone()
        })
        .is_err()
    );
    assert!(PathReceiptStatus::from(&receipt).pending);
    assert_eq!(fs::read(path.join("sentinel")).unwrap(), b"foreign content");
    fs::remove_file(path.join("sentinel")).unwrap();
    run_cleanup_path(CleanupPath {
        receipt: receipt.clone(),
    })
    .unwrap();
    assert!(!path.exists());
    assert!(!PathReceiptStatus::from(&receipt).pending);
}

#[test]
fn failed_private_directory_open_retains_an_unverified_remnant_and_preserves_replacement() {
    if env::var_os("VMUX_LINK_DESCRIPTOR_PRESSURE_CHILD").is_none() {
        let status = Command::new(env::current_exe().unwrap())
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
        match fs::File::open("/dev/null") {
            Ok(file) => files.push(file),
            Err(error) => {
                exhausted = error.raw_os_error() == Some(libc::EMFILE);
                break;
            }
        }
    }
    let result = OwnedDirectory::try_from((&receipt, parent));
    drop(files);
    assert_eq!(
        unsafe { libc::setrlimit(libc::RLIMIT_NOFILE, &previous) },
        0
    );
    assert!(exhausted);
    assert!(result.is_err());
    assert!(PathReceiptStatus::from(&receipt).pending);
    let entries: Vec<_> = fs::read_dir(directory.path())
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .collect();
    assert_eq!(entries.len(), 1);
    let retained = directory.path().join("explicit-disposition");
    fs::rename(&entries[0], &retained).unwrap();
    fs::create_dir(&entries[0]).unwrap();
    fs::write(entries[0].join("sentinel"), b"foreign replacement").unwrap();
    assert!(
        run_cleanup_path(CleanupPath {
            receipt: receipt.clone()
        })
        .is_err()
    );
    assert_eq!(
        fs::read(entries[0].join("sentinel")).unwrap(),
        b"foreign replacement"
    );
    assert!(PathReceiptStatus::from(&receipt).pending);
    fs::remove_file(entries[0].join("sentinel")).unwrap();
    fs::remove_dir(&entries[0]).unwrap();
    assert!(
        run_cleanup_path(CleanupPath {
            receipt: receipt.clone()
        })
        .is_ok()
    );
    assert!(!PathReceiptStatus::from(&receipt).pending);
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
        fs::write(&source, b"managed input").unwrap();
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
    assert!(run_link_path(link, &CancelToken::default()).unwrap().0);
    assert_eq!(fs::read(&fixture.target).unwrap(), b"managed input");
    assert!(
        !run_link_path(fixture.link(), &CancelToken::default())
            .unwrap()
            .0
    );
    let unlink = fixture.unlink();
    let removal = unlink.receipt.clone();
    assert!(run_unlink_path(unlink, &CancelToken::default()).unwrap().0);
    run_cleanup_path(CleanupPath { receipt: removal }).unwrap();
    run_cleanup_path(CleanupPath { receipt }).unwrap();
    assert!(!fixture.target.parent().unwrap().exists());
}

#[test]
fn copied_parent_symlink_cannot_redirect_link_or_unlink_to_live_files() {
    let fixture = Fixture::new();
    let outside = tempfile::tempdir().unwrap();
    fs::create_dir(fixture.directory.path().join("home")).unwrap();
    symlink(
        outside.path(),
        fixture.directory.path().join("home/.config"),
    )
    .unwrap();
    assert!(run_link_path(fixture.link(), &CancelToken::default()).is_err());
    assert!(!outside.path().join("editor").exists());
    symlink(&fixture.source, outside.path().join("editor")).unwrap();
    assert!(run_unlink_path(fixture.unlink(), &CancelToken::default()).is_err());
    assert_eq!(
        fs::read(outside.path().join("editor")).unwrap(),
        b"managed input"
    );
}

#[test]
fn replacement_between_identity_capture_and_native_take_is_restored_without_deletion() {
    let fixture = Fixture::new();
    let link = fixture.link();
    let receipt = link.receipt.clone();
    run_link_path(link, &CancelToken::default()).unwrap();
    let _ = PathReceiptCommit::from(&receipt);
    let unlink = fixture.unlink();
    let pair = LinkPaths::try_from((
        unlink.source.clone(),
        unlink.target.clone(),
        unlink.boundary.clone(),
    ))
    .unwrap();
    let parent =
        NativeDirectory::try_from((&pair, false, &unlink.receipt, &CancelToken::default()))
            .unwrap();
    let name = OsString::try_from(&pair).unwrap();
    let original = OpenedEntry::try_from((&*parent.file, name.as_os_str()))
        .unwrap()
        .0;
    fs::remove_file(&fixture.target).unwrap();
    fs::write(&fixture.target, b"foreign replacement").unwrap();
    assert!(
        !PathChanged::try_from((
            &unlink.receipt,
            &pair,
            parent,
            name,
            original,
            &CancelToken::default(),
        ))
        .unwrap()
        .0
    );
    assert_eq!(fs::read(&fixture.target).unwrap(), b"foreign replacement");
}

#[test]
fn interrupted_parent_creation_cleans_owned_empty_directories_and_keeps_foreign_content() {
    for populated in [false, true] {
        let fixture = Fixture::new();
        let receipt = PathReceipt::default();
        let pair = LinkPaths::try_from((
            fixture.source.clone(),
            fixture.target.clone(),
            Some(fixture.directory.path().to_path_buf()),
        ))
        .unwrap();
        let parent =
            NativeDirectory::try_from((&pair, true, &receipt, &CancelToken::default())).unwrap();
        if populated {
            fs::write(
                fixture.target.parent().unwrap().join("foreign"),
                b"preserve",
            )
            .unwrap();
        }
        drop(parent);
        run_cleanup_path(CleanupPath { receipt }).unwrap();
        if populated {
            assert_eq!(
                fs::read(fixture.target.parent().unwrap().join("foreign")).unwrap(),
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
    let pair = LinkPaths::try_from((
        fixture.source.clone(),
        fixture.target.clone(),
        Some(fixture.directory.path().to_path_buf()),
    ))
    .unwrap();
    let parent =
        NativeDirectory::try_from((&pair, true, &receipt, &CancelToken::default())).unwrap();
    fs::write(&fixture.target, b"first foreign").unwrap();
    let slot = OwnedDirectory::try_from((&receipt, parent.clone())).unwrap();
    let holder = OsString::from("entry");
    let target_name = OsString::try_from(&pair).unwrap();
    ExclusiveRenameAt::try_from((
        &*parent.file,
        target_name.as_os_str(),
        &*slot.directory.file,
        holder.as_os_str(),
    ))
    .unwrap();
    fs::write(&fixture.target, b"second foreign").unwrap();
    let entry = DisplacedEntry {
        parent,
        name: target_name,
        slot,
        holder,
    };
    let retained = DirectoryLocation::try_from(&*entry.slot.directory.file)
        .unwrap()
        .0
        .join("entry");
    assert!(
        ExclusiveRenameAt::try_from((
            &*entry.slot.directory.file,
            entry.holder.as_os_str(),
            &*entry.parent.file,
            entry.name.as_os_str(),
        ))
        .is_err()
    );
    receipt.0.displaced_len.fetch_add(1, Ordering::AcqRel);
    let _ = receipt.0.displaced_tx.send(entry);
    assert!(
        run_cleanup_path(CleanupPath {
            receipt: receipt.clone()
        })
        .is_err()
    );
    assert_eq!(fs::read(&retained).unwrap(), b"first foreign");
    assert_eq!(fs::read(&fixture.target).unwrap(), b"second foreign");
    fs::remove_file(&fixture.target).unwrap();
    let _ = PathReceiptCommit::from(&receipt);
    run_cleanup_path(CleanupPath { receipt }).unwrap();
    assert_eq!(fs::read(&fixture.target).unwrap(), b"first foreign");
    assert!(!retained.exists());
}
