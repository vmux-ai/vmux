use std::collections::VecDeque;
#[cfg(test)]
use std::fs::OpenOptions;
use std::fs::{File, Metadata};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::str;

use vmux_api::session::Message;
use vmux_contract::session::history::{Boundary as HistoryBoundary, FileFacts, Received};

use super::ReadResult;
use crate::host::external::{BoundedLines, PROVIDER_LINE_LIMIT};
use crate::platform::FileIdentity;

pub(crate) struct FileConversation {
    #[cfg(test)]
    path: PathBuf,
}

impl FileConversation {
    pub(crate) const TAIL_BYTES: u64 = 16 * 1024 * 1024;
    pub(crate) const TAIL_MESSAGES: usize = 512;

    #[cfg(test)]
    pub(crate) fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
        }
    }

    #[cfg(test)]
    pub(crate) fn read(
        &self,
        cursor: Option<u64>,
        known: Option<&FileFacts>,
        tail_bytes: u64,
        decoder: impl FnMut(&str) -> Vec<Message>,
    ) -> Result<ReadResult, String> {
        let file = OpenOptions::new()
            .read(true)
            .open(&self.path)
            .map_err(|error| error.to_string())?;
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        ReadResult::try_from(FileReadOpen {
            path: &self.path,
            file,
            metadata,
            cursor,
            known,
            tail_bytes,
            decoder,
        })
    }

    #[cfg(test)]
    pub(crate) fn before(
        &self,
        boundary: HistoryBoundary,
        known: Option<&FileFacts>,
        decoder: impl FnMut(&str) -> Vec<Message>,
    ) -> Result<ReadResult, String> {
        let file = OpenOptions::new()
            .read(true)
            .open(&self.path)
            .map_err(|error| error.to_string())?;
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        ReadResult::try_from(FilePagination {
            path: &self.path,
            file,
            metadata,
            boundary,
            known,
            decoder,
        })
    }
}

pub(crate) struct FileReadOpen<'a, D> {
    pub(crate) path: &'a Path,
    pub(crate) file: File,
    pub(crate) metadata: Metadata,
    pub(crate) cursor: Option<u64>,
    pub(crate) known: Option<&'a FileFacts>,
    pub(crate) tail_bytes: u64,
    pub(crate) decoder: D,
}

impl<D: FnMut(&str) -> Vec<Message>> TryFrom<FileReadOpen<'_, D>> for ReadResult {
    type Error = String;

    fn try_from(read: FileReadOpen<'_, D>) -> Result<Self, Self::Error> {
        let physical_length = read.metadata.len();
        let identity = FileIdentity::try_from((read.path, &read.metadata))?.0;
        let mut file = FileCursor {
            file: read.file,
            length: physical_length,
            position: 0,
        };
        let length = u64::try_from(&mut file)?;
        let prefix = Vec::<u8>::try_from(&mut file)?;
        let unchanged = read.known.is_none_or(|known| {
            known.identity == identity
                && physical_length >= known.length
                && prefix.starts_with(&known.prefix)
        });
        let incremental = read.cursor.filter(|cursor| unchanged && *cursor <= length);
        let tail = incremental.is_none();
        let start = incremental.unwrap_or_else(|| length.saturating_sub(read.tail_bytes));
        let end = if tail {
            length
        } else {
            start
                .saturating_add(FileConversation::TAIL_BYTES)
                .min(length)
        };
        file.position = start;
        let start_aligned = bool::try_from(&mut file)?;
        file.position = end;
        let end_aligned = bool::try_from(&mut file)?;
        file.file
            .seek(SeekFrom::Start(start))
            .map_err(|error| error.to_string())?;
        ReadResult::try_from(ForwardWindow {
            path: read.path.to_path_buf(),
            file: file.file,
            physical_length,
            length,
            identity,
            prefix,
            start,
            end,
            start_aligned,
            end_aligned,
            tail,
            decoder: read.decoder,
        })
    }
}

pub(crate) struct FilePagination<'a, D> {
    pub(crate) path: &'a Path,
    pub(crate) file: File,
    pub(crate) metadata: Metadata,
    pub(crate) boundary: HistoryBoundary,
    pub(crate) known: Option<&'a FileFacts>,
    pub(crate) decoder: D,
}

impl<D: FnMut(&str) -> Vec<Message>> TryFrom<FilePagination<'_, D>> for ReadResult {
    type Error = String;

    fn try_from(page: FilePagination<'_, D>) -> Result<Self, Self::Error> {
        let length = page.metadata.len();
        let identity = FileIdentity::try_from((page.path, &page.metadata))?.0;
        let mut file = FileCursor {
            file: page.file,
            length,
            position: 0,
        };
        let prefix = Vec::<u8>::try_from(&mut file)?;
        if page.boundary.byte > length
            || page.known.is_some_and(|known| {
                known.identity != identity
                    || length < known.length
                    || !prefix.starts_with(&known.prefix)
            })
        {
            return Err("provider history changed during pagination".into());
        }
        let end = if page.boundary.message > 0 {
            file.file
                .seek(SeekFrom::Start(page.boundary.byte))
                .map_err(|error| error.to_string())?;
            let mut line = Vec::new();
            let size =
                BufReader::new(Read::by_ref(&mut file.file).take(PROVIDER_LINE_LIMIT as u64 + 1))
                    .read_until(b'\n', &mut line)
                    .map_err(|error| error.to_string())?;
            page.boundary.byte.saturating_add(size as u64).min(length)
        } else {
            page.boundary.byte
        };
        file.position = page.boundary.byte;
        let ignore = page.boundary.message == 0 && !bool::try_from(&mut file)?;
        let scanner = BackwardScanner {
            file: &mut file.file,
            boundary: page.boundary,
            end,
            ignore,
            decoder: page.decoder,
        };
        let (position, records) = TryFrom::try_from(scanner)?;
        let before = if records.len() == FileConversation::TAIL_MESSAGES {
            records
                .front()
                .map(|(position, _)| *position)
                .filter(|position| position.byte != 0 || position.message != 0)
        } else if position > 0 {
            Some(records.front().map_or(
                HistoryBoundary {
                    byte: position,
                    message: 0,
                },
                |(position, _)| *position,
            ))
        } else {
            None
        };
        if before.is_some_and(|before| before >= page.boundary) {
            return Err("provider history pagination did not advance".into());
        }
        let mut history = Received::from((Vec::new(), true));
        let mut positions = Vec::with_capacity(records.len());
        for (position, message) in records {
            history.entries.push((None, message));
            positions.push((position.byte, position.message));
        }
        let cursor = page.known.map_or(length, |known| known.cursor);
        history.file = Some(FileFacts {
            identity,
            prefix,
            length,
            cursor,
            positions,
            before,
        });
        Ok(ReadResult {
            path: Some(page.path.to_path_buf()),
            history,
            watch_paths: Vec::new(),
            cursor,
            complete: true,
        })
    }
}

struct FileCursor {
    file: File,
    length: u64,
    position: u64,
}

impl TryFrom<&mut FileCursor> for Vec<u8> {
    type Error = String;

    fn try_from(cursor: &mut FileCursor) -> Result<Self, Self::Error> {
        cursor
            .file
            .seek(SeekFrom::Start(0))
            .map_err(|error| error.to_string())?;
        let mut prefix = Vec::new();
        Read::by_ref(&mut cursor.file)
            .take(4096)
            .read_to_end(&mut prefix)
            .map_err(|error| error.to_string())?;
        Ok(prefix)
    }
}

impl TryFrom<&mut FileCursor> for bool {
    type Error = String;

    fn try_from(cursor: &mut FileCursor) -> Result<Self, Self::Error> {
        if cursor.position == 0 {
            return Ok(true);
        }
        cursor
            .file
            .seek(SeekFrom::Start(cursor.position - 1))
            .map_err(|error| error.to_string())?;
        let mut byte = [0];
        cursor
            .file
            .read_exact(&mut byte)
            .map_err(|error| error.to_string())?;
        Ok(byte[0] == b'\n')
    }
}

impl TryFrom<&mut FileCursor> for u64 {
    type Error = String;

    fn try_from(cursor: &mut FileCursor) -> Result<Self, Self::Error> {
        if cursor.length == 0 {
            return Ok(0);
        }
        cursor
            .file
            .seek(SeekFrom::Start(cursor.length - 1))
            .map_err(|error| error.to_string())?;
        let mut last = [0];
        cursor
            .file
            .read_exact(&mut last)
            .map_err(|error| error.to_string())?;
        if last[0] == b'\n' {
            return Ok(cursor.length);
        }
        let search_start = cursor.length.saturating_sub(PROVIDER_LINE_LIMIT as u64 + 1);
        cursor
            .file
            .seek(SeekFrom::Start(search_start))
            .map_err(|error| error.to_string())?;
        let mut trailing = Vec::new();
        Read::by_ref(&mut cursor.file)
            .take(cursor.length - search_start)
            .read_to_end(&mut trailing)
            .map_err(|error| error.to_string())?;
        if let Some(offset) = trailing.iter().rposition(|byte| *byte == b'\n') {
            return Ok(search_start + offset as u64 + 1);
        }
        if search_start == 0 {
            return Ok(0);
        }
        Ok(cursor.length)
    }
}

struct ForwardWindow<D> {
    path: PathBuf,
    file: File,
    physical_length: u64,
    length: u64,
    identity: String,
    prefix: Vec<u8>,
    start: u64,
    end: u64,
    start_aligned: bool,
    end_aligned: bool,
    tail: bool,
    decoder: D,
}

impl<D: FnMut(&str) -> Vec<Message>> TryFrom<ForwardWindow<D>> for ReadResult {
    type Error = String;

    fn try_from(mut window: ForwardWindow<D>) -> Result<Self, Self::Error> {
        let mut reader = BufReader::new(window.file.take(window.end.saturating_sub(window.start)));
        let skipped = if window.start > 0 && !window.start_aligned {
            reader
                .skip_until(b'\n')
                .map_err(|error| error.to_string())? as u64
        } else {
            0
        };
        let base = window.start.saturating_add(skipped);
        let mut messages = VecDeque::new();
        let mut lines = BoundedLines::from(reader);
        let mut discarded = false;
        let mut partial_start = None;
        while let Some(line) = lines.next() {
            let position = base.saturating_add(lines.line_start as u64);
            if !window.end_aligned && base.saturating_add(lines.consumed as u64) == window.end {
                partial_start = Some(position);
                break;
            }
            for (subrecord, message) in (window.decoder)(&line).into_iter().enumerate() {
                if window.tail && messages.len() == FileConversation::TAIL_MESSAGES {
                    messages.pop_front();
                    discarded = true;
                }
                messages.push_back((message, (position, subrecord)));
            }
            if !window.tail && messages.len() >= FileConversation::TAIL_MESSAGES {
                break;
            }
        }
        let consumed = base.saturating_add(lines.consumed as u64).min(window.end);
        let cursor = if window.tail {
            window.length
        } else {
            partial_start.unwrap_or(consumed)
        };
        let mut history = Received::from((Vec::new(), window.tail));
        let before = if window.tail && (discarded || window.start > 0) {
            messages
                .front()
                .map(|(_, (byte, message))| HistoryBoundary {
                    byte: *byte,
                    message: *message,
                })
                .or_else(|| {
                    (window.start > 0).then_some(HistoryBoundary {
                        byte: window.start,
                        message: 0,
                    })
                })
        } else {
            None
        };
        let mut positions = Vec::with_capacity(messages.len());
        for (message, position) in messages {
            history.entries.push((None, message));
            positions.push(position);
        }
        history.file = Some(FileFacts {
            before,
            identity: window.identity,
            prefix: window.prefix,
            length: window.physical_length,
            cursor,
            positions,
        });
        Ok(ReadResult {
            path: Some(window.path),
            history,
            watch_paths: Vec::new(),
            cursor,
            complete: cursor == window.length,
        })
    }
}

struct BackwardScanner<'a, D> {
    file: &'a mut File,
    boundary: HistoryBoundary,
    end: u64,
    ignore: bool,
    decoder: D,
}

impl<D: FnMut(&str) -> Vec<Message>> TryFrom<BackwardScanner<'_, D>>
    for (u64, VecDeque<(HistoryBoundary, Message)>)
{
    type Error = String;

    fn try_from(mut scanner: BackwardScanner<'_, D>) -> Result<Self, Self::Error> {
        let mut position = scanner.end;
        let mut scanned = 0u64;
        let mut line = Vec::new();
        let mut oversized = false;
        let mut records = VecDeque::new();
        let mut block = [0u8; 64 * 1024];
        'scan: while position > 0 {
            let start = position.saturating_sub(block.len() as u64);
            let count = (position - start) as usize;
            scanner
                .file
                .seek(SeekFrom::Start(start))
                .map_err(|error| error.to_string())?;
            scanner
                .file
                .read_exact(&mut block[..count])
                .map_err(|error| error.to_string())?;
            for index in (0..count).rev() {
                let at = start + index as u64;
                scanned += 1;
                position = at;
                if block[index] == b'\n' {
                    if !scanner.ignore && !oversized && !line.is_empty() {
                        line.reverse();
                        if let Ok(text) = str::from_utf8(&line) {
                            for (message, content) in
                                (scanner.decoder)(text).into_iter().enumerate().rev()
                            {
                                let record = HistoryBoundary {
                                    byte: at + 1,
                                    message,
                                };
                                if record < scanner.boundary {
                                    records.push_front((record, content));
                                    if records.len() == FileConversation::TAIL_MESSAGES {
                                        break 'scan;
                                    }
                                }
                            }
                        }
                    }
                    line.clear();
                    oversized = false;
                    scanner.ignore = false;
                    if scanned >= FileConversation::TAIL_BYTES {
                        break 'scan;
                    }
                } else if !scanner.ignore && !oversized {
                    if line.len() == PROVIDER_LINE_LIMIT {
                        line.clear();
                        oversized = true;
                    } else {
                        line.push(block[index]);
                    }
                }
                if scanned >= FileConversation::TAIL_BYTES && (scanner.ignore || oversized) {
                    break 'scan;
                }
            }
        }
        if position == 0
            && !scanner.ignore
            && !oversized
            && !line.is_empty()
            && records.len() < FileConversation::TAIL_MESSAGES
        {
            line.reverse();
            if let Ok(text) = str::from_utf8(&line) {
                for (message, content) in (scanner.decoder)(text).into_iter().enumerate().rev() {
                    let record = HistoryBoundary { byte: 0, message };
                    if record < scanner.boundary {
                        records.push_front((record, content));
                        if records.len() == FileConversation::TAIL_MESSAGES {
                            break;
                        }
                    }
                }
            }
        }
        Ok((position, records))
    }
}
