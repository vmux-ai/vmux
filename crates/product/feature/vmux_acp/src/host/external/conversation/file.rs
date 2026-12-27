use std::collections::VecDeque;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use vmux_api::session::Message;
use vmux_contract::session::history::{Boundary as HistoryBoundary, FileFacts, Received};

use super::ReadResult;
use crate::host::external::{BoundedLines, PROVIDER_LINE_LIMIT};
use crate::platform::FileIdentity;

pub(crate) struct FileConversation {
    path: PathBuf,
}

impl FileConversation {
    pub(crate) const TAIL_BYTES: u64 = 16 * 1024 * 1024;
    pub(crate) const TAIL_MESSAGES: usize = 512;

    pub(crate) fn new(path: &Path) -> Self {
        Self {
            path: path.to_path_buf(),
        }
    }

    pub(crate) fn read_open(
        &self,
        file: File,
        metadata: std::fs::Metadata,
        cursor: Option<u64>,
        known: Option<&FileFacts>,
        tail_bytes: u64,
        decoder: impl FnMut(&str) -> Vec<Message>,
    ) -> Result<ReadResult, String> {
        let mut file = FileCursor::from_open(file, metadata);
        let physical_length = file.length;
        let identity = file.identity(&self.path)?;
        let length = file.complete_length()?;
        let prefix = file.read_prefix()?;
        let unchanged = known.is_none_or(|known| {
            known.identity == identity
                && physical_length >= known.length
                && prefix.starts_with(&known.prefix)
        });
        let incremental = cursor.filter(|cursor| unchanged && *cursor <= length);
        let tail = incremental.is_none();
        let start = incremental.unwrap_or_else(|| length.saturating_sub(tail_bytes));
        let end = if tail {
            length
        } else {
            start.saturating_add(Self::TAIL_BYTES).min(length)
        };
        let start_aligned = file.line_boundary(start)?;
        let end_aligned = file.line_boundary(end)?;
        file.seek_start(start)?;
        let window = ForwardWindow {
            file: file.file,
            start,
            end,
            start_aligned,
            end_aligned,
            tail,
            decoder,
        };
        let (messages, discarded, partial_start, consumed) = window.read()?;
        let cursor = if tail {
            length
        } else {
            partial_start.unwrap_or(consumed)
        };
        let mut history = Received::messages(Vec::new(), tail);
        let before = if tail && (discarded || start > 0) {
            messages
                .front()
                .map(|(_, (byte, message))| HistoryBoundary {
                    byte: *byte,
                    message: *message,
                })
                .or_else(|| {
                    (start > 0).then_some(HistoryBoundary {
                        byte: start,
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
            identity,
            prefix,
            length: physical_length,
            cursor,
            positions,
        });
        Ok(ReadResult {
            path: Some(self.path.clone()),
            history,
            watch_paths: Vec::new(),
            cursor,
            complete: cursor == length,
        })
    }

    pub(crate) fn before_open(
        &self,
        file: File,
        metadata: std::fs::Metadata,
        boundary: HistoryBoundary,
        known: Option<&FileFacts>,
        decoder: impl FnMut(&str) -> Vec<Message>,
    ) -> Result<ReadResult, String> {
        FilePagination(&self.path).before(file, metadata, boundary, known, decoder)
    }

    #[cfg(test)]
    pub(crate) fn read(
        &self,
        cursor: Option<u64>,
        known: Option<&FileFacts>,
        tail_bytes: u64,
        decoder: impl FnMut(&str) -> Vec<Message>,
    ) -> Result<ReadResult, String> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .open(&self.path)
            .map_err(|error| error.to_string())?;
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        self.read_open(file, metadata, cursor, known, tail_bytes, decoder)
    }

    #[cfg(test)]
    pub(crate) fn before(
        &self,
        boundary: HistoryBoundary,
        known: Option<&FileFacts>,
        decoder: impl FnMut(&str) -> Vec<Message>,
    ) -> Result<ReadResult, String> {
        let file = std::fs::OpenOptions::new()
            .read(true)
            .open(&self.path)
            .map_err(|error| error.to_string())?;
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        self.before_open(file, metadata, boundary, known, decoder)
    }
}

struct FilePagination<'a>(&'a Path);

impl FilePagination<'_> {
    fn before(
        &self,
        file: File,
        metadata: std::fs::Metadata,
        boundary: HistoryBoundary,
        known: Option<&FileFacts>,
        decoder: impl FnMut(&str) -> Vec<Message>,
    ) -> Result<ReadResult, String> {
        let mut file = FileCursor::from_open(file, metadata);
        let length = file.length;
        let identity = file.identity(self.0)?;
        let prefix = file.read_prefix()?;
        if boundary.byte > length
            || known.is_some_and(|known| {
                known.identity != identity
                    || length < known.length
                    || !prefix.starts_with(&known.prefix)
            })
        {
            return Err("provider history changed during pagination".into());
        }
        let end = if boundary.message > 0 {
            file.line_end(boundary.byte)?
        } else {
            boundary.byte
        };
        let ignore = boundary.message == 0 && !file.line_boundary(boundary.byte)?;
        let scanner = BackwardScanner {
            file: &mut file.file,
            boundary,
            ignore,
            decoder,
        };
        let (position, records) = scanner.scan(end)?;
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
        if before.is_some_and(|before| before >= boundary) {
            return Err("provider history pagination did not advance".into());
        }
        let mut history = Received::messages(Vec::new(), true);
        let mut positions = Vec::with_capacity(records.len());
        for (position, message) in records {
            history.entries.push((None, message));
            positions.push((position.byte, position.message));
        }
        let cursor = known.map_or(length, |known| known.cursor);
        history.file = Some(FileFacts {
            identity,
            prefix,
            length,
            cursor,
            positions,
            before,
        });
        Ok(ReadResult {
            path: Some(self.0.to_path_buf()),
            history,
            watch_paths: Vec::new(),
            cursor,
            complete: true,
        })
    }
}

struct FileCursor {
    file: File,
    metadata: std::fs::Metadata,
    length: u64,
}

impl FileCursor {
    fn from_open(file: File, metadata: std::fs::Metadata) -> Self {
        let length = metadata.len();
        Self {
            file,
            metadata,
            length,
        }
    }

    fn identity(&self, path: &Path) -> Result<String, String> {
        FileIdentity::try_from((path, &self.metadata)).map(|identity| identity.0)
    }

    fn seek_start(&mut self, position: u64) -> Result<(), String> {
        self.file
            .seek(SeekFrom::Start(position))
            .map(|_| ())
            .map_err(|error| error.to_string())
    }

    fn read_prefix(&mut self) -> Result<Vec<u8>, String> {
        self.seek_start(0)?;
        let mut prefix = Vec::new();
        Read::by_ref(&mut self.file)
            .take(4096)
            .read_to_end(&mut prefix)
            .map_err(|error| error.to_string())?;
        Ok(prefix)
    }

    fn line_end(&mut self, offset: u64) -> Result<u64, String> {
        self.seek_start(offset)?;
        let mut line = Vec::new();
        let size =
            BufReader::new(Read::by_ref(&mut self.file).take(PROVIDER_LINE_LIMIT as u64 + 1))
                .read_until(b'\n', &mut line)
                .map_err(|error| error.to_string())?;
        Ok(offset.saturating_add(size as u64).min(self.length))
    }

    fn line_boundary(&mut self, position: u64) -> Result<bool, String> {
        if position == 0 {
            return Ok(true);
        }
        self.seek_start(position - 1)?;
        let mut byte = [0];
        self.file
            .read_exact(&mut byte)
            .map_err(|error| error.to_string())?;
        Ok(byte[0] == b'\n')
    }

    fn complete_length(&mut self) -> Result<u64, String> {
        if self.length == 0 {
            return Ok(0);
        }
        self.seek_start(self.length - 1)?;
        let mut last = [0];
        self.file
            .read_exact(&mut last)
            .map_err(|error| error.to_string())?;
        if last[0] == b'\n' {
            return Ok(self.length);
        }
        let search_start = self.length.saturating_sub(PROVIDER_LINE_LIMIT as u64 + 1);
        self.seek_start(search_start)?;
        let mut trailing = Vec::new();
        Read::by_ref(&mut self.file)
            .take(self.length - search_start)
            .read_to_end(&mut trailing)
            .map_err(|error| error.to_string())?;
        if let Some(offset) = trailing.iter().rposition(|byte| *byte == b'\n') {
            return Ok(search_start + offset as u64 + 1);
        }
        if search_start == 0 {
            return Ok(0);
        }
        Ok(self.length)
    }
}

struct ForwardWindow<D> {
    file: File,
    start: u64,
    end: u64,
    start_aligned: bool,
    end_aligned: bool,
    tail: bool,
    decoder: D,
}

impl<D: FnMut(&str) -> Vec<Message>> ForwardWindow<D> {
    fn read(
        mut self,
    ) -> Result<(VecDeque<(Message, (u64, usize))>, bool, Option<u64>, u64), String> {
        let mut reader = BufReader::new(self.file.take(self.end.saturating_sub(self.start)));
        let skipped = if self.start > 0 && !self.start_aligned {
            reader
                .skip_until(b'\n')
                .map_err(|error| error.to_string())? as u64
        } else {
            0
        };
        let base = self.start.saturating_add(skipped);
        let mut messages = VecDeque::new();
        let mut lines = BoundedLines::new(reader);
        let mut discarded = false;
        let mut partial_start = None;
        while let Some(line) = lines.next() {
            let position = base.saturating_add(lines.line_start() as u64);
            if !self.end_aligned && base.saturating_add(lines.consumed() as u64) == self.end {
                partial_start = Some(position);
                break;
            }
            for (subrecord, message) in (self.decoder)(&line).into_iter().enumerate() {
                if self.tail && messages.len() == FileConversation::TAIL_MESSAGES {
                    messages.pop_front();
                    discarded = true;
                }
                messages.push_back((message, (position, subrecord)));
            }
            if !self.tail && messages.len() >= FileConversation::TAIL_MESSAGES {
                break;
            }
        }
        let consumed = base.saturating_add(lines.consumed() as u64).min(self.end);
        Ok((messages, discarded, partial_start, consumed))
    }
}

struct BackwardScanner<'a, D> {
    file: &'a mut File,
    boundary: HistoryBoundary,
    ignore: bool,
    decoder: D,
}

impl<D: FnMut(&str) -> Vec<Message>> BackwardScanner<'_, D> {
    fn push_reversed_line(
        &mut self,
        line: &mut [u8],
        byte_offset: u64,
        records: &mut VecDeque<(HistoryBoundary, Message)>,
    ) -> bool {
        line.reverse();
        if let Ok(text) = std::str::from_utf8(line) {
            for (message, content) in (self.decoder)(text).into_iter().enumerate().rev() {
                let record = HistoryBoundary {
                    byte: byte_offset,
                    message,
                };
                if record < self.boundary {
                    records.push_front((record, content));
                    if records.len() == FileConversation::TAIL_MESSAGES {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn scan(mut self, end: u64) -> Result<(u64, VecDeque<(HistoryBoundary, Message)>), String> {
        let mut position = end;
        let mut scanned = 0u64;
        let mut line = Vec::new();
        let mut oversized = false;
        let mut records = VecDeque::new();
        let mut block = [0u8; 64 * 1024];
        'scan: while position > 0 {
            let start = position.saturating_sub(block.len() as u64);
            let count = (position - start) as usize;
            self.file
                .seek(SeekFrom::Start(start))
                .map_err(|error| error.to_string())?;
            self.file
                .read_exact(&mut block[..count])
                .map_err(|error| error.to_string())?;
            for index in (0..count).rev() {
                let at = start + index as u64;
                scanned += 1;
                position = at;
                if block[index] == b'\n' {
                    if !self.ignore
                        && !oversized
                        && !line.is_empty()
                        && self.push_reversed_line(&mut line, at + 1, &mut records)
                    {
                        break 'scan;
                    }
                    line.clear();
                    oversized = false;
                    self.ignore = false;
                    if scanned >= FileConversation::TAIL_BYTES {
                        break 'scan;
                    }
                } else if !self.ignore && !oversized {
                    if line.len() == PROVIDER_LINE_LIMIT {
                        line.clear();
                        oversized = true;
                    } else {
                        line.push(block[index]);
                    }
                }
                if scanned >= FileConversation::TAIL_BYTES && (self.ignore || oversized) {
                    break 'scan;
                }
            }
        }
        if position == 0
            && !self.ignore
            && !oversized
            && !line.is_empty()
            && records.len() < FileConversation::TAIL_MESSAGES
        {
            self.push_reversed_line(&mut line, 0, &mut records);
        }
        Ok((position, records))
    }
}
