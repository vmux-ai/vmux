use std::error::Error;
use std::fmt;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Component, Path, PathBuf};

use flate2::read::GzDecoder;
use tar::Archive;
use zip::ZipArchive;

use crate::platform::installer::{
    ArchiveModeSet, ArchiveSymlinkCreated, RegularNonReparse, RegularReadFlagsApplied,
    SameFileVerified,
};

#[cfg(test)]
mod tests;

const MAX_ARCHIVE_ENTRIES: usize = 100_000;
const MAX_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArchiveError {
    Io(String),
    InvalidInputFile,
    InvalidZipHeader,
    UnsafePath(String),
    MissingLinkTarget(String),
    UnsupportedEntryType,
    TooManyEntries { max_entries: usize },
    SizeLimitExceeded { max_bytes: u64 },
    Zip(String),
    Platform(String),
}

impl fmt::Display for ArchiveError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(detail) | Self::Zip(detail) | Self::Platform(detail) => {
                formatter.write_str(detail)
            }
            Self::InvalidInputFile => formatter.write_str("archive input must be a regular file"),
            Self::InvalidZipHeader => formatter.write_str("invalid ZIP central directory entry"),
            Self::UnsafePath(path) => write!(formatter, "unsafe archive path: {path}"),
            Self::MissingLinkTarget(path) => write!(formatter, "tar link has no target: {path}"),
            Self::UnsupportedEntryType => formatter.write_str("unsupported tar entry type"),
            Self::TooManyEntries { max_entries } => {
                write!(
                    formatter,
                    "archive contains more than {max_entries} entries"
                )
            }
            Self::SizeLimitExceeded { max_bytes } => {
                write!(formatter, "archive expands beyond {max_bytes} bytes")
            }
        }
    }
}

impl Error for ArchiveError {}

impl From<io::Error> for ArchiveError {
    fn from(error: io::Error) -> Self {
        Self::Io(error.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ArchiveKind {
    Gz,
    TarGz,
    Zip,
    Raw,
}

impl From<&str> for ArchiveKind {
    fn from(file: &str) -> Self {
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
}

#[derive(Clone, Copy)]
pub struct ExtractArchiveRequest<'a> {
    pub kind: ArchiveKind,
    pub file: &'a Path,
    pub destination: &'a Path,
    pub single_name: &'a str,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArchiveExtracted(pub ());

impl TryFrom<ExtractArchiveRequest<'_>> for ArchiveExtracted {
    type Error = ArchiveError;

    fn try_from(request: ExtractArchiveRequest<'_>) -> Result<Self, Self::Error> {
        fs::create_dir_all(request.destination)?;
        match request.kind {
            ArchiveKind::Gz | ArchiveKind::Raw => {
                let output = request
                    .destination
                    .join(ArchivePath::try_from(Path::new(request.single_name))?.0);
                let input = RegularInputFile::try_from(request.file)?.0;
                if request.kind == ArchiveKind::Gz {
                    let _ = CopiedEntry::try_from(CopyEntryRequest {
                        reader: GzDecoder::new(input),
                        output: &output,
                        declared: 0,
                        written: 0,
                        limit: MAX_ARCHIVE_BYTES,
                    })?;
                } else {
                    let _ = CopiedEntry::try_from(CopyEntryRequest {
                        reader: input,
                        output: &output,
                        declared: 0,
                        written: 0,
                        limit: MAX_ARCHIVE_BYTES,
                    })?;
                }
                Ok(Self(()))
            }
            ArchiveKind::TarGz => {
                let _ = TarGzExtracted::try_from((request.file, request.destination))?;
                Ok(Self(()))
            }
            ArchiveKind::Zip => {
                let _ = ZipExtracted::try_from(BoundedZipExtract {
                    file: request.file,
                    destination: request.destination,
                    max_bytes: MAX_ARCHIVE_BYTES,
                })?;
                Ok(Self(()))
            }
        }
    }
}

struct RegularInputFile(File);

impl TryFrom<&Path> for RegularInputFile {
    type Error = ArchiveError;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        if !RegularNonReparse::from(&fs::symlink_metadata(path)?).0 {
            return Err(ArchiveError::InvalidInputFile);
        }
        let mut options = OpenOptions::new();
        let _ = RegularReadFlagsApplied::from(options.read(true));
        let file = options.open(path)?;
        if !RegularNonReparse::from(&file.metadata()?).0 {
            return Err(ArchiveError::InvalidInputFile);
        }
        Ok(Self(file))
    }
}

struct OptionalArchivePath(Option<PathBuf>);

impl TryFrom<&Path> for OptionalArchivePath {
    type Error = ArchiveError;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        let mut relative = PathBuf::new();
        for component in path.components() {
            match component {
                Component::Normal(component) => relative.push(component),
                Component::CurDir => {}
                _ => return Err(ArchiveError::UnsafePath(path.display().to_string())),
            }
        }
        if relative.as_os_str().is_empty() {
            return Ok(Self(None));
        }
        Ok(Self(Some(relative)))
    }
}

struct ArchivePath(PathBuf);

impl TryFrom<&Path> for ArchivePath {
    type Error = ArchiveError;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        OptionalArchivePath::try_from(path)?
            .0
            .map(Self)
            .ok_or_else(|| ArchiveError::UnsafePath(path.display().to_string()))
    }
}

struct ZipEntryMode(Option<u32>);

impl TryFrom<(&mut File, u64, Option<u32>)> for ZipEntryMode {
    type Error = ArchiveError;

    fn try_from(
        (headers, offset, standard): (&mut File, u64, Option<u32>),
    ) -> Result<Self, Self::Error> {
        if standard.is_some() {
            return Ok(Self(standard));
        }
        headers.seek(SeekFrom::Start(offset))?;
        let mut header = [0u8; 46];
        headers.read_exact(&mut header)?;
        if &header[..4] != b"PK\x01\x02" {
            return Err(ArchiveError::InvalidZipHeader);
        }
        if header[5] != 19 {
            return Ok(Self(None));
        }
        let attributes = u32::from_le_bytes([header[38], header[39], header[40], header[41]]);
        let mode = attributes >> 16;
        Ok(Self((mode != 0).then_some(mode)))
    }
}

enum TarLinkKind {
    Symbolic,
    Hard,
}

struct TarLink {
    kind: TarLinkKind,
    output: PathBuf,
    target: PathBuf,
}

struct TarLinkCreated(());

impl TryFrom<(TarLink, &Path)> for TarLinkCreated {
    type Error = ArchiveError;

    fn try_from((link, destination): (TarLink, &Path)) -> Result<Self, Self::Error> {
        if let Some(parent) = link.output.parent() {
            fs::create_dir_all(parent)?;
        }
        match link.kind {
            TarLinkKind::Symbolic => {
                ArchiveSymlinkCreated::try_from((link.target.as_path(), link.output.as_path()))
                    .map(|_| Self(()))
                    .map_err(ArchiveError::Platform)
            }
            TarLinkKind::Hard => {
                fs::hard_link(destination.join(&link.target), link.output)?;
                Ok(Self(()))
            }
        }
    }
}

struct CopyEntryRequest<'a, R> {
    reader: R,
    output: &'a Path,
    declared: u64,
    written: u64,
    limit: u64,
}

struct CopiedEntry(u64);

impl<R: Read> TryFrom<CopyEntryRequest<'_, R>> for CopiedEntry {
    type Error = ArchiveError;

    fn try_from(mut request: CopyEntryRequest<'_, R>) -> Result<Self, Self::Error> {
        let max_bytes = request.limit;
        if request
            .written
            .checked_add(request.declared)
            .is_none_or(|total| total > max_bytes)
        {
            return Err(ArchiveError::SizeLimitExceeded { max_bytes });
        }
        let remaining = max_bytes - request.written;
        if let Some(parent) = request.output.parent() {
            fs::create_dir_all(parent)?;
        }
        let mut output_file = File::create(request.output)?;
        let copy_result = (|| -> Result<u64, ArchiveError> {
            let mut limited = request.reader.by_ref().take(remaining.saturating_add(1));
            let written = io::copy(&mut limited, &mut output_file)?;
            if written > remaining {
                return Err(ArchiveError::SizeLimitExceeded { max_bytes });
            }
            output_file.flush()?;
            Ok(written)
        })();
        let copied = match copy_result {
            Ok(written) => written,
            Err(error) => {
                drop(output_file);
                let _ = fs::remove_file(request.output);
                return Err(error);
            }
        };
        let total = request
            .written
            .checked_add(copied)
            .filter(|total| *total <= max_bytes)
            .ok_or(ArchiveError::SizeLimitExceeded { max_bytes })?;
        Ok(Self(total))
    }
}

struct TarGzExtracted(());

impl TryFrom<(&Path, &Path)> for TarGzExtracted {
    type Error = ArchiveError;

    fn try_from((file, destination): (&Path, &Path)) -> Result<Self, Self::Error> {
        let file = RegularInputFile::try_from(file)?.0;
        let decoder = GzDecoder::new(file);
        let mut archive = Archive::new(decoder);
        let entries = archive.entries()?;
        let mut entry_count = 0usize;
        let mut written = 0u64;
        let mut links = Vec::new();
        for entry in entries {
            entry_count += 1;
            if entry_count > MAX_ARCHIVE_ENTRIES {
                return Err(ArchiveError::TooManyEntries {
                    max_entries: MAX_ARCHIVE_ENTRIES,
                });
            }
            let mut entry = entry?;
            let path = entry.path()?;
            let kind = entry.header().entry_type();
            let Some(relative) = OptionalArchivePath::try_from(path.as_ref())?.0 else {
                if kind.is_dir() {
                    continue;
                }
                return Err(ArchiveError::UnsafePath(path.display().to_string()));
            };
            let output = destination.join(&relative);
            if kind.is_symlink() || kind.is_hard_link() {
                let target = entry
                    .link_name()?
                    .ok_or_else(|| ArchiveError::MissingLinkTarget(path.display().to_string()))?;
                let link_kind = if kind.is_symlink() {
                    TarLinkKind::Symbolic
                } else {
                    TarLinkKind::Hard
                };
                links.push(TarLink {
                    kind: link_kind,
                    output,
                    target: ArchivePath::try_from(target.as_ref())?.0,
                });
                continue;
            }
            if kind.is_dir() {
                fs::create_dir_all(&output)?;
                continue;
            }
            if !kind.is_file() {
                return Err(ArchiveError::UnsupportedEntryType);
            }
            let size = entry.size();
            let mode = entry.header().mode().ok();
            written = CopiedEntry::try_from(CopyEntryRequest {
                reader: &mut entry,
                output: &output,
                declared: size,
                written,
                limit: MAX_ARCHIVE_BYTES,
            })?
            .0;
            if let Some(mode) = mode {
                ArchiveModeSet::try_from((&*output, mode)).map_err(ArchiveError::Platform)?;
            }
        }
        for link in links {
            let _ = TarLinkCreated::try_from((link, destination))?;
        }
        Ok(Self(()))
    }
}

#[derive(Clone, Copy)]
struct BoundedZipExtract<'a> {
    file: &'a Path,
    destination: &'a Path,
    max_bytes: u64,
}

struct ZipExtracted(());

impl TryFrom<BoundedZipExtract<'_>> for ZipExtracted {
    type Error = ArchiveError;

    fn try_from(input: BoundedZipExtract<'_>) -> Result<Self, Self::Error> {
        let mut headers = RegularInputFile::try_from(input.file)?.0;
        let file = RegularInputFile::try_from(input.file)?.0;
        let _ = SameFileVerified::try_from((&headers, &file)).map_err(ArchiveError::Platform)?;
        let mut archive =
            ZipArchive::new(file).map_err(|error| ArchiveError::Zip(error.to_string()))?;
        if archive.len() > MAX_ARCHIVE_ENTRIES {
            return Err(ArchiveError::TooManyEntries {
                max_entries: MAX_ARCHIVE_ENTRIES,
            });
        }
        let mut written = 0u64;
        for index in 0..archive.len() {
            let mut entry = archive
                .by_index(index)
                .map_err(|error| ArchiveError::Zip(error.to_string()))?;
            let enclosed = entry
                .enclosed_name()
                .ok_or_else(|| ArchiveError::UnsafePath(entry.name().to_string()))?;
            let Some(relative) = OptionalArchivePath::try_from(enclosed.as_path())?.0 else {
                if entry.is_dir() {
                    continue;
                }
                return Err(ArchiveError::UnsafePath(entry.name().to_string()));
            };
            let output = input.destination.join(&relative);
            let mode = ZipEntryMode::try_from((
                &mut headers,
                entry.central_header_start(),
                entry.unix_mode(),
            ))?;
            if mode.0.is_some_and(|bits| bits & 0o170000 == 0o120000) {
                continue;
            }
            if entry.is_dir() {
                fs::create_dir_all(&output)?;
                continue;
            }
            let size = entry.size();
            written = CopiedEntry::try_from(CopyEntryRequest {
                reader: &mut entry,
                output: &output,
                declared: size,
                written,
                limit: input.max_bytes,
            })?
            .0;
            if let Some(mode) = mode.0 {
                ArchiveModeSet::try_from((&*output, mode)).map_err(ArchiveError::Platform)?;
            }
        }
        Ok(Self(()))
    }
}
