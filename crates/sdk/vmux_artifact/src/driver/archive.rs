use std::io::{Read, Seek, SeekFrom, Write};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};

struct ZipEntryMode(Option<u32>);

impl ZipEntryMode {
    fn read(
        headers: &mut std::fs::File,
        offset: u64,
        standard: Option<u32>,
    ) -> Result<Self, String> {
        if standard.is_some() {
            return Ok(Self(standard));
        }
        headers
            .seek(SeekFrom::Start(offset))
            .map_err(|error| error.to_string())?;
        let mut header = [0u8; 46];
        headers
            .read_exact(&mut header)
            .map_err(|error| error.to_string())?;
        if &header[..4] != b"PK\x01\x02" {
            return Err("invalid ZIP central directory entry".to_string());
        }
        if header[5] != 19 {
            return Ok(Self(None));
        }
        let attributes = u32::from_le_bytes(header[38..42].try_into().unwrap());
        let mode = attributes >> 16;
        Ok(Self((mode != 0).then_some(mode)))
    }

    fn is_symlink(&self) -> bool {
        self.0.is_some_and(|mode| mode & 0o170000 == 0o120000)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    Gz,
    TarGz,
    Zip,
    Raw,
}

struct ArchivePath(PathBuf);

impl ArchivePath {
    fn parse(path: &Path) -> Result<Self, String> {
        Self::parse_optional(path)?
            .ok_or_else(|| format!("unsafe archive path: {}", path.display()))
    }

    fn parse_optional(path: &Path) -> Result<Option<Self>, String> {
        let mut relative = PathBuf::new();
        for component in path.components() {
            match component {
                Component::Normal(component) => relative.push(component),
                Component::CurDir => {}
                _ => return Err(format!("unsafe archive path: {}", path.display())),
            }
        }
        if relative.as_os_str().is_empty() {
            return Ok(None);
        }
        Ok(Some(Self(relative)))
    }

    fn join(&self, destination: &Path) -> PathBuf {
        destination.join(&self.0)
    }
}

enum TarLinkKind {
    Symbolic,
    Hard,
}

struct TarLink {
    kind: TarLinkKind,
    output: PathBuf,
    target: ArchivePath,
}

impl TarLink {
    fn new(kind: TarLinkKind, output: PathBuf, target: &Path) -> Result<Self, String> {
        Ok(Self {
            kind,
            output,
            target: ArchivePath::parse(target)?,
        })
    }

    fn create(self, destination: &Path) -> Result<(), String> {
        if let Some(parent) = self.output.parent() {
            std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        match self.kind {
            TarLinkKind::Symbolic => {
                #[cfg(unix)]
                {
                    std::os::unix::fs::symlink(&self.target.0, &self.output)
                        .map_err(|error| error.to_string())
                }
                #[cfg(not(unix))]
                {
                    Err("symbolic links are unsupported on this platform".to_string())
                }
            }
            TarLinkKind::Hard => std::fs::hard_link(self.target.join(destination), self.output)
                .map_err(|error| error.to_string()),
        }
    }
}

struct ExpandedSize;

impl ExpandedSize {
    const MAX_BYTES: u64 = 2 * 1024 * 1024 * 1024;

    fn copy(reader: impl Read, writer: impl Write) -> Result<(), String> {
        Self::copy_bounded(reader, writer, Self::MAX_BYTES, Self::MAX_BYTES).map(|_| ())
    }

    fn copy_bounded(
        mut reader: impl Read,
        mut writer: impl Write,
        remaining: u64,
        max_bytes: u64,
    ) -> Result<u64, String> {
        let mut limited = reader.by_ref().take(remaining.saturating_add(1));
        let written =
            std::io::copy(&mut limited, &mut writer).map_err(|error| error.to_string())?;
        if written > remaining {
            return Err(format!("archive expands beyond {max_bytes} bytes"));
        }
        writer.flush().map_err(|error| error.to_string())?;
        Ok(written)
    }
}

impl ArchiveKind {
    const MAX_ENTRIES: usize = 100_000;

    pub fn for_file(file: &str) -> Self {
        let file = file.to_ascii_lowercase();
        if file.ends_with(".tar.gz") || file.ends_with(".tgz") {
            Self::TarGz
        } else if file.ends_with(".gz") {
            Self::Gz
        } else if file.ends_with(".zip") {
            Self::Zip
        } else {
            Self::Raw
        }
    }

    fn open_regular_file(path: &Path) -> Result<std::fs::File, String> {
        let pre_meta = std::fs::symlink_metadata(path).map_err(|error| error.to_string())?;
        if pre_meta.file_type().is_symlink() || !pre_meta.file_type().is_file() {
            return Err("archive input must be a regular file".to_string());
        }
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        #[cfg(unix)]
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        let file = options.open(path).map_err(|error| error.to_string())?;
        if !file
            .metadata()
            .map_err(|error| error.to_string())?
            .file_type()
            .is_file()
        {
            return Err("archive input must be a regular file".to_string());
        }
        Ok(file)
    }

    pub fn extract(self, file: &Path, destination: &Path, single_name: &str) -> Result<(), String> {
        std::fs::create_dir_all(destination).map_err(|error| error.to_string())?;
        match self {
            Self::Gz => {
                let relative = ArchivePath::parse(Path::new(single_name))?;
                let file = Self::open_regular_file(file)?;
                let decoder = flate2::read::GzDecoder::new(file);
                let output = relative.join(destination);
                if let Some(parent) = output.parent() {
                    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                }
                let output = std::fs::File::create(output).map_err(|error| error.to_string())?;
                ExpandedSize::copy(decoder, output)
            }
            Self::TarGz => Self::extract_tar_gz(file, destination),
            Self::Zip => Self::extract_zip(file, destination),
            Self::Raw => {
                let relative = ArchivePath::parse(Path::new(single_name))?;
                let input = Self::open_regular_file(file)?;
                let output_path = relative.join(destination);
                if let Some(parent) = output_path.parent() {
                    std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
                }
                let output =
                    std::fs::File::create(output_path).map_err(|error| error.to_string())?;
                ExpandedSize::copy(input, output)
            }
        }
    }

    fn extract_tar_gz(file: &Path, destination: &Path) -> Result<(), String> {
        let file = Self::open_regular_file(file)?;
        let decoder = flate2::read::GzDecoder::new(file);
        let mut archive = tar::Archive::new(decoder);
        let entries = archive.entries().map_err(|error| error.to_string())?;
        let mut entry_count = 0usize;
        let mut expanded = 0u64;
        let mut links = Vec::new();
        for entry in entries {
            entry_count += 1;
            if entry_count > Self::MAX_ENTRIES {
                return Err(format!(
                    "archive contains more than {} entries",
                    Self::MAX_ENTRIES
                ));
            }
            let mut entry = entry.map_err(|error| error.to_string())?;
            let path = entry.path().map_err(|error| error.to_string())?;
            let kind = entry.header().entry_type();
            let Some(relative) = ArchivePath::parse_optional(&path)? else {
                if kind.is_dir() {
                    continue;
                }
                return Err(format!("unsafe archive path: {}", path.display()));
            };
            let output = relative.join(destination);
            if kind.is_symlink() || kind.is_hard_link() {
                let target = entry
                    .link_name()
                    .map_err(|error| error.to_string())?
                    .ok_or_else(|| format!("tar link has no target: {}", path.display()))?;
                let link_kind = if kind.is_symlink() {
                    TarLinkKind::Symbolic
                } else {
                    TarLinkKind::Hard
                };
                links.push(TarLink::new(link_kind, output, &target)?);
                continue;
            }
            if kind.is_dir() {
                std::fs::create_dir_all(&output).map_err(|error| error.to_string())?;
                continue;
            }
            if !kind.is_file() {
                return Err("unsupported tar entry type".to_string());
            }
            let size = entry.size();
            if expanded
                .checked_add(size)
                .is_none_or(|total| total > ExpandedSize::MAX_BYTES)
            {
                return Err(format!(
                    "archive expands beyond {} bytes",
                    ExpandedSize::MAX_BYTES
                ));
            }
            let remaining = ExpandedSize::MAX_BYTES - expanded;
            if let Some(parent) = output.parent() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            let mode = entry.header().mode().ok();
            let mut output_file =
                std::fs::File::create(&output).map_err(|error| error.to_string())?;
            let written = match ExpandedSize::copy_bounded(
                &mut entry,
                &mut output_file,
                remaining,
                ExpandedSize::MAX_BYTES,
            ) {
                Ok(written) => written,
                Err(error) => {
                    drop(output_file);
                    let _ = std::fs::remove_file(&output);
                    return Err(error);
                }
            };
            expanded = expanded
                .checked_add(written)
                .filter(|total| *total <= ExpandedSize::MAX_BYTES)
                .ok_or_else(|| {
                    format!("archive expands beyond {} bytes", ExpandedSize::MAX_BYTES)
                })?;
            #[cfg(unix)]
            if let Some(mode) = mode {
                std::fs::set_permissions(&output, std::fs::Permissions::from_mode(mode & 0o777))
                    .map_err(|error| error.to_string())?;
            }
        }
        for link in links {
            link.create(destination)?;
        }
        Ok(())
    }

    fn extract_zip(file: &Path, destination: &Path) -> Result<(), String> {
        Self::extract_zip_bounded(file, destination, ExpandedSize::MAX_BYTES)
    }

    fn extract_zip_bounded(file: &Path, destination: &Path, max_bytes: u64) -> Result<(), String> {
        let mut headers = Self::open_regular_file(file)?;
        let file = Self::open_regular_file(file)?;
        #[cfg(unix)]
        {
            let first = headers.metadata().map_err(|error| error.to_string())?;
            let second = file.metadata().map_err(|error| error.to_string())?;
            if first.dev() != second.dev() || first.ino() != second.ino() {
                return Err("archive file changed during extraction".to_string());
            }
        }
        let mut archive = zip::ZipArchive::new(file).map_err(|error| error.to_string())?;
        if archive.len() > Self::MAX_ENTRIES {
            return Err(format!(
                "archive contains more than {} entries",
                Self::MAX_ENTRIES
            ));
        }
        let mut expanded = 0u64;
        for index in 0..archive.len() {
            let mut entry = archive.by_index(index).map_err(|error| error.to_string())?;
            let enclosed = entry
                .enclosed_name()
                .ok_or_else(|| format!("unsafe archive path: {}", entry.name()))?;
            let Some(relative) = ArchivePath::parse_optional(&enclosed)? else {
                if entry.is_dir() {
                    continue;
                }
                return Err(format!("unsafe archive path: {}", entry.name()));
            };
            let output = relative.join(destination);
            let mode = ZipEntryMode::read(
                &mut headers,
                entry.central_header_start(),
                entry.unix_mode(),
            )?;
            if mode.is_symlink() {
                continue;
            }
            if entry.is_dir() {
                std::fs::create_dir_all(&output).map_err(|error| error.to_string())?;
                continue;
            }
            if expanded
                .checked_add(entry.size())
                .is_none_or(|total| total > max_bytes)
            {
                return Err(format!("archive expands beyond {max_bytes} bytes"));
            }
            let remaining = max_bytes - expanded;
            if let Some(parent) = output.parent() {
                std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
            }
            let mut output_file =
                std::fs::File::create(&output).map_err(|error| error.to_string())?;
            let written = match ExpandedSize::copy_bounded(
                &mut entry,
                &mut output_file,
                remaining,
                max_bytes,
            ) {
                Ok(written) => written,
                Err(error) => {
                    drop(output_file);
                    let _ = std::fs::remove_file(&output);
                    return Err(error);
                }
            };
            expanded = expanded
                .checked_add(written)
                .filter(|total| *total <= max_bytes)
                .ok_or_else(|| format!("archive expands beyond {max_bytes} bytes"))?;
            #[cfg(unix)]
            if let Some(mode) = mode.0 {
                std::fs::set_permissions(&output, std::fs::Permissions::from_mode(mode & 0o777))
                    .map_err(|error| error.to_string())?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_detection() {
        assert_eq!(ArchiveKind::for_file("x.tar.gz"), ArchiveKind::TarGz);
        assert_eq!(ArchiveKind::for_file("x.tgz"), ArchiveKind::TarGz);
        assert_eq!(
            ArchiveKind::for_file("rust-analyzer-aarch64-apple-darwin.gz"),
            ArchiveKind::Gz
        );
        assert_eq!(ArchiveKind::for_file("x.zip"), ArchiveKind::Zip);
        assert_eq!(ArchiveKind::for_file("plain-binary"), ArchiveKind::Raw);
    }

    #[test]
    fn extracts_gz_single_file() {
        let tmp = tempfile::tempdir().unwrap();
        let gz = tmp.path().join("payload.gz");
        {
            let file = std::fs::File::create(&gz).unwrap();
            let mut encoder = flate2::write::GzEncoder::new(file, flate2::Compression::default());
            encoder.write_all(b"binary-contents").unwrap();
            encoder.finish().unwrap();
        }
        let dest = tmp.path().join("out");
        ArchiveKind::Gz.extract(&gz, &dest, "server").unwrap();
        assert_eq!(
            std::fs::read(dest.join("server")).unwrap(),
            b"binary-contents"
        );
    }

    #[test]
    fn extracts_zip() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("a.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options: zip::write::FileOptions<()> = zip::write::FileOptions::default();
            writer.start_file("inner.txt", options).unwrap();
            writer.write_all(b"zipped").unwrap();
            writer.finish().unwrap();
        }
        let dest = tmp.path().join("out");
        ArchiveKind::Zip.extract(&zip_path, &dest, "_").unwrap();
        assert_eq!(std::fs::read(dest.join("inner.txt")).unwrap(), b"zipped");
    }

    #[cfg(unix)]
    #[test]
    fn extracted_zip_helpers_remain_executable() {
        for host in [3, 19] {
            let tmp = tempfile::tempdir().unwrap();
            let zip_path = tmp.path().join("agent.zip");
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options: zip::write::FileOptions<()> =
                zip::write::FileOptions::default().unix_permissions(0o755);
            for name in ["claude-agent-acp", "runtime/claude"] {
                writer.start_file(name, options).unwrap();
                writer.write_all(b"#!/bin/sh\nprintf native-ready").unwrap();
            }
            writer.finish().unwrap();
            let mut offsets = Vec::new();
            let mut archive =
                zip::ZipArchive::new(std::fs::File::open(&zip_path).unwrap()).unwrap();
            for index in 0..archive.len() {
                offsets.push(archive.by_index(index).unwrap().central_header_start() + 5);
            }
            drop(archive);
            let mut file = std::fs::OpenOptions::new()
                .write(true)
                .open(&zip_path)
                .unwrap();
            for offset in offsets {
                file.seek(SeekFrom::Start(offset)).unwrap();
                file.write_all(&[host]).unwrap();
            }
            drop(file);
            let destination = tmp.path().join("out");
            ArchiveKind::Zip
                .extract(&zip_path, &destination, "_")
                .unwrap();
            for name in ["claude-agent-acp", "runtime/claude"] {
                let output = std::process::Command::new(destination.join(name))
                    .output()
                    .unwrap();
                assert!(output.status.success());
                assert_eq!(output.stdout, b"native-ready");
            }
        }
    }

    #[test]
    fn extracts_tar_gz_with_root_directory_entry() {
        let tmp = tempfile::tempdir().unwrap();
        let tar_path = tmp.path().join("agent.tar.gz");
        {
            let file = std::fs::File::create(&tar_path).unwrap();
            let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::default());
            let mut builder = tar::Builder::new(encoder);

            let mut root = tar::Header::new_gnu();
            root.set_entry_type(tar::EntryType::Directory);
            root.set_mode(0o755);
            root.set_size(0);
            root.set_cksum();
            builder
                .append_data(&mut root, "./", std::io::empty())
                .unwrap();

            let payload = b"agent-binary";
            let mut executable = tar::Header::new_gnu();
            executable.set_entry_type(tar::EntryType::Regular);
            executable.set_mode(0o755);
            executable.set_size(payload.len() as u64);
            executable.set_cksum();
            builder
                .append_data(&mut executable, "./vibe-acp", payload.as_slice())
                .unwrap();
            builder.finish().unwrap();
        }
        let dest = tmp.path().join("out");
        ArchiveKind::TarGz.extract(&tar_path, &dest, "_").unwrap();
        assert_eq!(
            std::fs::read(dest.join("vibe-acp")).unwrap(),
            b"agent-binary"
        );
    }

    #[cfg(unix)]
    #[test]
    fn extracts_safe_tar_links() {
        let tmp = tempfile::tempdir().unwrap();
        let tar_path = tmp.path().join("agent.tar.gz");
        {
            let file = std::fs::File::create(&tar_path).unwrap();
            let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::default());
            let mut builder = tar::Builder::new(encoder);

            let payload = b"python-runtime";
            let mut runtime = tar::Header::new_gnu();
            runtime.set_entry_type(tar::EntryType::Regular);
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

            let mut symbolic = tar::Header::new_gnu();
            symbolic.set_entry_type(tar::EntryType::Symlink);
            symbolic.set_mode(0o755);
            symbolic.set_size(0);
            symbolic
                .set_link_name("Python.framework/Versions/3.12/Python")
                .unwrap();
            symbolic.set_cksum();
            builder
                .append_data(&mut symbolic, "_internal/Python", std::io::empty())
                .unwrap();

            let mut hard = tar::Header::new_gnu();
            hard.set_entry_type(tar::EntryType::Link);
            hard.set_mode(0o755);
            hard.set_size(0);
            hard.set_link_name("_internal/Python.framework/Versions/3.12/Python")
                .unwrap();
            hard.set_cksum();
            builder
                .append_data(&mut hard, "python-hard-link", std::io::empty())
                .unwrap();
            builder.finish().unwrap();
        }
        let dest = tmp.path().join("out");
        ArchiveKind::TarGz.extract(&tar_path, &dest, "_").unwrap();

        assert_eq!(
            std::fs::read(dest.join("_internal/Python")).unwrap(),
            b"python-runtime"
        );
        assert_eq!(
            std::fs::read(dest.join("python-hard-link")).unwrap(),
            b"python-runtime"
        );
    }

    #[test]
    fn rejects_escaping_tar_link() {
        let tmp = tempfile::tempdir().unwrap();
        let tar_path = tmp.path().join("agent.tar.gz");
        {
            let file = std::fs::File::create(&tar_path).unwrap();
            let encoder = flate2::write::GzEncoder::new(file, flate2::Compression::default());
            let mut builder = tar::Builder::new(encoder);
            let mut link = tar::Header::new_gnu();
            link.set_entry_type(tar::EntryType::Symlink);
            link.set_mode(0o755);
            link.set_size(0);
            link.set_link_name("../escape").unwrap();
            link.set_cksum();
            builder
                .append_data(&mut link, "unsafe-link", std::io::empty())
                .unwrap();
            builder.finish().unwrap();
        }
        let dest = tmp.path().join("out");

        assert!(ArchiveKind::TarGz.extract(&tar_path, &dest, "_").is_err());
        assert!(!tmp.path().join("escape").exists());
    }

    #[test]
    fn rejects_zip_path_traversal() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("a.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options: zip::write::FileOptions<()> = zip::write::FileOptions::default();
            writer.start_file("../escape", options).unwrap();
            writer.write_all(b"escaped").unwrap();
            writer.finish().unwrap();
        }
        let dest = tmp.path().join("out");
        assert!(ArchiveKind::Zip.extract(&zip_path, &dest, "_").is_err());
        assert!(!tmp.path().join("escape").exists());
    }

    #[test]
    fn rejects_unsafe_single_file_name() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("payload");
        std::fs::write(&file, b"payload").unwrap();
        let dest = tmp.path().join("out");
        assert!(ArchiveKind::Raw.extract(&file, &dest, "../escape").is_err());
        assert!(!tmp.path().join("escape").exists());
    }

    #[test]
    fn rejects_zip_exceeding_actual_expanded_size_even_with_spoofed_header() {
        let tmp = tempfile::tempdir().unwrap();
        let zip_path = tmp.path().join("bomb.zip");
        {
            let file = std::fs::File::create(&zip_path).unwrap();
            let mut writer = zip::ZipWriter::new(file);
            let options: zip::write::FileOptions<()> = zip::write::FileOptions::default()
                .compression_method(zip::CompressionMethod::Deflated);
            writer.start_file("bomb.txt", options).unwrap();
            writer.write_all(&[b'a'; 256]).unwrap();
            writer.finish().unwrap();
        }
        let (local_offset, central_offset) = {
            let mut archive =
                zip::ZipArchive::new(std::fs::File::open(&zip_path).unwrap()).unwrap();
            let entry = archive.by_index(0).unwrap();
            (entry.header_start(), entry.central_header_start())
        };
        let mut raw = std::fs::OpenOptions::new()
            .write(true)
            .open(&zip_path)
            .unwrap();
        let spoofed = 1u32.to_le_bytes();
        raw.seek(SeekFrom::Start(local_offset + 22)).unwrap();
        raw.write_all(&spoofed).unwrap();
        raw.seek(SeekFrom::Start(central_offset + 24)).unwrap();
        raw.write_all(&spoofed).unwrap();
        drop(raw);

        let dest = tmp.path().join("out");
        let err = ArchiveKind::extract_zip_bounded(&zip_path, &dest, 16).unwrap_err();
        assert!(err.contains("16 bytes"), "unexpected error: {err}");
        assert!(!dest.join("bomb.txt").exists());
    }

    #[cfg(unix)]
    #[test]
    fn extract_rejects_symlinks_and_fifos() {
        let tmp = tempfile::tempdir().unwrap();
        let target = tmp.path().join("payload");
        std::fs::write(&target, b"data").unwrap();
        let link = tmp.path().join("link");
        std::os::unix::fs::symlink(&target, &link).unwrap();
        let fifo = tmp.path().join("pipe");
        let cname = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(cname.as_ptr(), 0o600) }, 0);

        let dest = tmp.path().join("out");
        for kind in [
            ArchiveKind::Raw,
            ArchiveKind::Gz,
            ArchiveKind::TarGz,
            ArchiveKind::Zip,
        ] {
            assert!(kind.extract(&link, &dest, "bin").is_err());
            assert!(kind.extract(&fifo, &dest, "bin").is_err());
        }
    }
}
