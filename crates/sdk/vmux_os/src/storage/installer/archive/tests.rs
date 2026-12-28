#[cfg(unix)]
use std::ffi::CString;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Seek, SeekFrom, Write};
#[cfg(unix)]
use std::os::unix::fs as unix_fs;
#[cfg(unix)]
use std::process::Command;

use flate2::Compression;
use flate2::write::GzEncoder;
use tar::{Builder, EntryType, Header};
use vmux_test::TestTempDir;
use zip::write::FileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

use super::{
    ArchiveExtracted, ArchiveKind, BoundedZipExtract, ExtractArchiveRequest, ZipExtracted,
};

#[test]
fn kind_detection() {
    assert_eq!(ArchiveKind::from("x.tar.gz"), ArchiveKind::TarGz);
    assert_eq!(ArchiveKind::from("x.tgz"), ArchiveKind::TarGz);
    assert_eq!(
        ArchiveKind::from("rust-analyzer-aarch64-apple-darwin.gz"),
        ArchiveKind::Gz
    );
    assert_eq!(ArchiveKind::from("x.zip"), ArchiveKind::Zip);
    assert_eq!(ArchiveKind::from("plain-binary"), ArchiveKind::Raw);
}

#[test]
fn extracts_gz_single_file() {
    let tmp = TestTempDir::new("vmux-os-archive").unwrap();
    let gz = tmp.path().join("payload.gz");
    {
        let file = File::create(&gz).unwrap();
        let mut encoder = GzEncoder::new(file, Compression::default());
        encoder.write_all(b"binary-contents").unwrap();
        encoder.finish().unwrap();
    }
    let dest = tmp.path().join("out");
    ArchiveExtracted::try_from(ExtractArchiveRequest {
        kind: ArchiveKind::Gz,
        file: &gz,
        destination: &dest,
        single_name: "server",
    })
    .unwrap();
    assert_eq!(fs::read(dest.join("server")).unwrap(), b"binary-contents");
}

#[test]
fn extracts_zip() {
    let tmp = TestTempDir::new("vmux-os-archive").unwrap();
    let zip_path = tmp.path().join("a.zip");
    {
        let file = File::create(&zip_path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options: FileOptions<()> = FileOptions::default();
        writer.start_file("inner.txt", options).unwrap();
        writer.write_all(b"zipped").unwrap();
        writer.finish().unwrap();
    }
    let dest = tmp.path().join("out");
    ArchiveExtracted::try_from(ExtractArchiveRequest {
        kind: ArchiveKind::Zip,
        file: &zip_path,
        destination: &dest,
        single_name: "_",
    })
    .unwrap();
    assert_eq!(fs::read(dest.join("inner.txt")).unwrap(), b"zipped");
}

#[cfg(unix)]
#[test]
fn extracted_zip_helpers_remain_executable() {
    for host in [3, 19] {
        let tmp = TestTempDir::new("vmux-os-archive").unwrap();
        let zip_path = tmp.path().join("agent.zip");
        let file = File::create(&zip_path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options: FileOptions<()> = FileOptions::default().unix_permissions(0o755);
        for name in ["claude-agent-acp", "runtime/claude"] {
            writer.start_file(name, options).unwrap();
            writer.write_all(b"#!/bin/sh\nprintf native-ready").unwrap();
        }
        writer.finish().unwrap();
        let mut offsets = Vec::new();
        let mut archive = ZipArchive::new(File::open(&zip_path).unwrap()).unwrap();
        for index in 0..archive.len() {
            offsets.push(archive.by_index(index).unwrap().central_header_start() + 5);
        }
        drop(archive);
        let mut file = OpenOptions::new().write(true).open(&zip_path).unwrap();
        for offset in offsets {
            file.seek(SeekFrom::Start(offset)).unwrap();
            file.write_all(&[host]).unwrap();
        }
        drop(file);
        let destination = tmp.path().join("out");
        ArchiveExtracted::try_from(ExtractArchiveRequest {
            kind: ArchiveKind::Zip,
            file: &zip_path,
            destination: &destination,
            single_name: "_",
        })
        .unwrap();
        for name in ["claude-agent-acp", "runtime/claude"] {
            let output = Command::new(destination.join(name)).output().unwrap();
            assert!(output.status.success());
            assert_eq!(output.stdout, b"native-ready");
        }
    }
}

#[test]
fn extracts_tar_gz_with_root_directory_entry() {
    let tmp = TestTempDir::new("vmux-os-archive").unwrap();
    let tar_path = tmp.path().join("agent.tar.gz");
    {
        let file = File::create(&tar_path).unwrap();
        let encoder = GzEncoder::new(file, Compression::default());
        let mut builder = Builder::new(encoder);

        let mut root = Header::new_gnu();
        root.set_entry_type(EntryType::Directory);
        root.set_mode(0o755);
        root.set_size(0);
        root.set_cksum();
        builder.append_data(&mut root, "./", io::empty()).unwrap();

        let payload = b"agent-binary";
        let mut executable = Header::new_gnu();
        executable.set_entry_type(EntryType::Regular);
        executable.set_mode(0o755);
        executable.set_size(payload.len() as u64);
        executable.set_cksum();
        builder
            .append_data(&mut executable, "./vibe-acp", payload.as_slice())
            .unwrap();
        builder.finish().unwrap();
    }
    let dest = tmp.path().join("out");
    ArchiveExtracted::try_from(ExtractArchiveRequest {
        kind: ArchiveKind::TarGz,
        file: &tar_path,
        destination: &dest,
        single_name: "_",
    })
    .unwrap();
    assert_eq!(fs::read(dest.join("vibe-acp")).unwrap(), b"agent-binary");
}

#[cfg(unix)]
#[test]
fn extracts_safe_tar_links() {
    let tmp = TestTempDir::new("vmux-os-archive").unwrap();
    let tar_path = tmp.path().join("agent.tar.gz");
    {
        let file = File::create(&tar_path).unwrap();
        let encoder = GzEncoder::new(file, Compression::default());
        let mut builder = Builder::new(encoder);

        let payload = b"python-runtime";
        let mut runtime = Header::new_gnu();
        runtime.set_entry_type(EntryType::Regular);
        runtime.set_mode(0o755);
        runtime.set_size(payload.len() as u64);
        runtime.set_cksum();
        builder
            .append_data(
                &mut runtime,
                "_internal/Python.framework/Versions/3.12/Python",
                payload.as_slice(),
            )
            .unwrap();

        let mut symbolic = Header::new_gnu();
        symbolic.set_entry_type(EntryType::Symlink);
        symbolic.set_mode(0o755);
        symbolic.set_size(0);
        symbolic
            .set_link_name("Python.framework/Versions/3.12/Python")
            .unwrap();
        symbolic.set_cksum();
        builder
            .append_data(&mut symbolic, "_internal/Python", io::empty())
            .unwrap();

        let mut hard = Header::new_gnu();
        hard.set_entry_type(EntryType::Link);
        hard.set_mode(0o755);
        hard.set_size(0);
        hard.set_link_name("_internal/Python.framework/Versions/3.12/Python")
            .unwrap();
        hard.set_cksum();
        builder
            .append_data(&mut hard, "python-hard-link", io::empty())
            .unwrap();
        builder.finish().unwrap();
    }
    let dest = tmp.path().join("out");
    ArchiveExtracted::try_from(ExtractArchiveRequest {
        kind: ArchiveKind::TarGz,
        file: &tar_path,
        destination: &dest,
        single_name: "_",
    })
    .unwrap();

    assert_eq!(
        fs::read(dest.join("_internal/Python")).unwrap(),
        b"python-runtime"
    );
    assert_eq!(
        fs::read(dest.join("python-hard-link")).unwrap(),
        b"python-runtime"
    );
}

#[test]
fn rejects_escaping_tar_link() {
    let tmp = TestTempDir::new("vmux-os-archive").unwrap();
    let tar_path = tmp.path().join("agent.tar.gz");
    {
        let file = File::create(&tar_path).unwrap();
        let encoder = GzEncoder::new(file, Compression::default());
        let mut builder = Builder::new(encoder);
        let mut link = Header::new_gnu();
        link.set_entry_type(EntryType::Symlink);
        link.set_mode(0o755);
        link.set_size(0);
        link.set_link_name("../escape").unwrap();
        link.set_cksum();
        builder
            .append_data(&mut link, "unsafe-link", io::empty())
            .unwrap();
        builder.finish().unwrap();
    }
    let dest = tmp.path().join("out");

    assert!(
        ArchiveExtracted::try_from(ExtractArchiveRequest {
            kind: ArchiveKind::TarGz,
            file: &tar_path,
            destination: &dest,
            single_name: "_",
        })
        .is_err()
    );
    assert!(!tmp.path().join("escape").exists());
}

#[test]
fn rejects_zip_path_traversal() {
    let tmp = TestTempDir::new("vmux-os-archive").unwrap();
    let zip_path = tmp.path().join("a.zip");
    {
        let file = File::create(&zip_path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options: FileOptions<()> = FileOptions::default();
        writer.start_file("../escape", options).unwrap();
        writer.write_all(b"escaped").unwrap();
        writer.finish().unwrap();
    }
    let dest = tmp.path().join("out");
    assert!(
        ArchiveExtracted::try_from(ExtractArchiveRequest {
            kind: ArchiveKind::Zip,
            file: &zip_path,
            destination: &dest,
            single_name: "_",
        })
        .is_err()
    );
    assert!(!tmp.path().join("escape").exists());
}

#[test]
fn rejects_unsafe_single_file_name() {
    let tmp = TestTempDir::new("vmux-os-archive").unwrap();
    let file = tmp.path().join("payload");
    fs::write(&file, b"payload").unwrap();
    let dest = tmp.path().join("out");
    assert!(
        ArchiveExtracted::try_from(ExtractArchiveRequest {
            kind: ArchiveKind::Raw,
            file: &file,
            destination: &dest,
            single_name: "../escape",
        })
        .is_err()
    );
    assert!(!tmp.path().join("escape").exists());
}

#[test]
fn rejects_zip_exceeding_actual_expanded_size_even_with_spoofed_header() {
    let tmp = TestTempDir::new("vmux-os-archive").unwrap();
    let zip_path = tmp.path().join("bomb.zip");
    {
        let file = File::create(&zip_path).unwrap();
        let mut writer = ZipWriter::new(file);
        let options: FileOptions<()> =
            FileOptions::default().compression_method(CompressionMethod::Deflated);
        writer.start_file("bomb.txt", options).unwrap();
        writer.write_all(&[b'a'; 256]).unwrap();
        writer.finish().unwrap();
    }
    let (local_offset, central_offset) = {
        let mut archive = ZipArchive::new(File::open(&zip_path).unwrap()).unwrap();
        let entry = archive.by_index(0).unwrap();
        (entry.header_start(), entry.central_header_start())
    };
    let mut raw = OpenOptions::new().write(true).open(&zip_path).unwrap();
    let spoofed = 1u32.to_le_bytes();
    raw.seek(SeekFrom::Start(local_offset + 22)).unwrap();
    raw.write_all(&spoofed).unwrap();
    raw.seek(SeekFrom::Start(central_offset + 24)).unwrap();
    raw.write_all(&spoofed).unwrap();
    drop(raw);

    let dest = tmp.path().join("out");
    let err = ZipExtracted::try_from(BoundedZipExtract {
        file: &zip_path,
        destination: &dest,
        max_bytes: 16,
    })
    .err()
    .expect("expected size limit error");
    assert!(
        err.to_string().contains("16 bytes"),
        "unexpected error: {err}"
    );
    assert!(!dest.join("bomb.txt").exists());
}

#[cfg(unix)]
#[test]
fn extract_rejects_symlinks_and_fifos() {
    let tmp = TestTempDir::new("vmux-os-archive").unwrap();
    let target = tmp.path().join("payload");
    fs::write(&target, b"data").unwrap();
    let link = tmp.path().join("link");
    unix_fs::symlink(&target, &link).unwrap();
    let fifo = tmp.path().join("pipe");
    let cname = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
    assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);

    let dest = tmp.path().join("out");
    for kind in [
        ArchiveKind::Raw,
        ArchiveKind::Gz,
        ArchiveKind::TarGz,
        ArchiveKind::Zip,
    ] {
        assert!(
            ArchiveExtracted::try_from(ExtractArchiveRequest {
                kind,
                file: &link,
                destination: &dest,
                single_name: "bin",
            })
            .is_err()
        );
        assert!(
            ArchiveExtracted::try_from(ExtractArchiveRequest {
                kind,
                file: &fifo,
                destination: &dest,
                single_name: "bin",
            })
            .is_err()
        );
    }
}
