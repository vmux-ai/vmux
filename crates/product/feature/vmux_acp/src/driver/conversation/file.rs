use std::collections::VecDeque;
use std::fs::{File, Metadata};
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom};
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::Path;
use std::time::UNIX_EPOCH;

use vmux_api::session::Message;
use vmux_session::history::{Boundary as HistoryBoundary, FileFacts, Received};

use super::{Decoder, ReadResult};
use crate::driver::fs::ExternalFsIo;
use crate::host::external::{BoundedLines, PROVIDER_LINE_LIMIT};

pub(crate) struct FileConversation;

impl FileConversation {
    pub(crate) const TAIL_BYTES: u64 = 16 * 1024 * 1024;
    pub(crate) const TAIL_MESSAGES: usize = 512;

    fn read_prefix(file: &mut File) -> Result<Vec<u8>, String> {
        file.seek(SeekFrom::Start(0))
            .map_err(|error| error.to_string())?;
        let mut prefix = Vec::new();
        Read::by_ref(file)
            .take(4096)
            .read_to_end(&mut prefix)
            .map_err(|error| error.to_string())?;
        Ok(prefix)
    }

    #[allow(clippy::type_complexity)]
    fn read_window(
        file: File,
        start: u64,
        end: u64,
        start_aligned: bool,
        end_aligned: bool,
        tail: bool,
        mut decoder: impl Decoder,
    ) -> Result<(VecDeque<(Message, (u64, usize))>, bool, Option<u64>, u64), String> {
        let mut reader = BufReader::new(file.take(end.saturating_sub(start)));
        let skipped = if start > 0 && !start_aligned {
            reader
                .skip_until(b'\n')
                .map_err(|error| error.to_string())? as u64
        } else {
            0
        };
        let base = start.saturating_add(skipped);
        let mut messages = VecDeque::new();
        let mut lines = BoundedLines::new(reader);
        let mut discarded = false;
        let mut partial_start = None;
        while let Some(line) = lines.next() {
            let position = base.saturating_add(lines.line_start() as u64);
            if !end_aligned && base.saturating_add(lines.consumed() as u64) == end {
                partial_start = Some(position);
                break;
            }
            for (subrecord, message) in decoder.messages(&line).into_iter().enumerate() {
                if tail && messages.len() == Self::TAIL_MESSAGES {
                    messages.pop_front();
                    discarded = true;
                }
                messages.push_back((message, (position, subrecord)));
            }
            if !tail && messages.len() >= Self::TAIL_MESSAGES {
                break;
            }
        }
        let consumed = base.saturating_add(lines.consumed() as u64).min(end);
        Ok((messages, discarded, partial_start, consumed))
    }

    pub(crate) fn read(
        path: &Path,
        cursor: Option<u64>,
        known: Option<&FileFacts>,
        tail_bytes: u64,
        decoder: impl Decoder,
    ) -> Result<ReadResult, String> {
        let mut file = ExternalFsIo::open(path).map_err(|error| error.to_string())?;
        let metadata = ExternalFsIo::file_metadata(&file).map_err(|error| error.to_string())?;
        let physical_length = metadata.len();
        let identity = Self::identity(path, &metadata)?;
        let length = Self::complete_length(&mut file, physical_length)?;
        let prefix = Self::read_prefix(&mut file)?;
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
        let start_aligned = Self::line_boundary(&mut file, start)?;
        let end_aligned = Self::line_boundary(&mut file, end)?;
        file.seek(SeekFrom::Start(start))
            .map_err(|error| error.to_string())?;
        let (messages, discarded, partial_start, consumed) =
            Self::read_window(file, start, end, start_aligned, end_aligned, tail, decoder)?;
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
            path: Some(path.to_path_buf()),
            history,
            watch_paths: Vec::new(),
            cursor,
            complete: cursor == length,
        })
    }

    fn push_reversed_line(
        line: &mut [u8],
        byte_offset: u64,
        boundary: HistoryBoundary,
        decoder: &mut impl Decoder,
        records: &mut VecDeque<(HistoryBoundary, Message)>,
    ) -> bool {
        line.reverse();
        if let Ok(text) = std::str::from_utf8(line) {
            for (message, content) in decoder.messages(text).into_iter().enumerate().rev() {
                let record = HistoryBoundary {
                    byte: byte_offset,
                    message,
                };
                if record < boundary {
                    records.push_front((record, content));
                    if records.len() == Self::TAIL_MESSAGES {
                        return true;
                    }
                }
            }
        }
        false
    }

    fn scan_before(
        file: &mut File,
        end: u64,
        boundary: HistoryBoundary,
        mut ignore: bool,
        mut decoder: impl Decoder,
    ) -> Result<(u64, VecDeque<(HistoryBoundary, Message)>), String> {
        let mut position = end;
        let mut scanned = 0u64;
        let mut line = Vec::new();
        let mut oversized = false;
        let mut records = VecDeque::new();
        let mut block = [0u8; 64 * 1024];
        'scan: while position > 0 {
            let start = position.saturating_sub(block.len() as u64);
            let count = (position - start) as usize;
            file.seek(SeekFrom::Start(start))
                .map_err(|error| error.to_string())?;
            file.read_exact(&mut block[..count])
                .map_err(|error| error.to_string())?;
            for index in (0..count).rev() {
                let at = start + index as u64;
                scanned += 1;
                position = at;
                if block[index] == b'\n' {
                    if !ignore
                        && !oversized
                        && !line.is_empty()
                        && Self::push_reversed_line(
                            &mut line,
                            at + 1,
                            boundary,
                            &mut decoder,
                            &mut records,
                        )
                    {
                        break 'scan;
                    }
                    line.clear();
                    oversized = false;
                    ignore = false;
                    if scanned >= Self::TAIL_BYTES {
                        break 'scan;
                    }
                } else if !ignore && !oversized {
                    if line.len() == PROVIDER_LINE_LIMIT {
                        line.clear();
                        oversized = true;
                    } else {
                        line.push(block[index]);
                    }
                }
                if scanned >= Self::TAIL_BYTES && (ignore || oversized) {
                    break 'scan;
                }
            }
        }
        if position == 0
            && !ignore
            && !oversized
            && !line.is_empty()
            && records.len() < Self::TAIL_MESSAGES
        {
            Self::push_reversed_line(&mut line, 0, boundary, &mut decoder, &mut records);
        }
        Ok((position, records))
    }

    pub(crate) fn before(
        path: &Path,
        boundary: HistoryBoundary,
        known: Option<&FileFacts>,
        decoder: impl Decoder,
    ) -> Result<ReadResult, String> {
        let mut file = ExternalFsIo::open(path).map_err(|error| error.to_string())?;
        let metadata = ExternalFsIo::file_metadata(&file).map_err(|error| error.to_string())?;
        let length = metadata.len();
        let identity = Self::identity(path, &metadata)?;
        let prefix = Self::read_prefix(&mut file)?;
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
            file.seek(SeekFrom::Start(boundary.byte))
                .map_err(|error| error.to_string())?;
            let mut line = Vec::new();
            let size = BufReader::new(Read::by_ref(&mut file).take(PROVIDER_LINE_LIMIT as u64 + 1))
                .read_until(b'\n', &mut line)
                .map_err(|error| error.to_string())?;
            boundary.byte.saturating_add(size as u64).min(length)
        } else {
            boundary.byte
        };
        let ignore = boundary.message == 0 && !Self::line_boundary(&mut file, boundary.byte)?;
        let (position, records) = Self::scan_before(&mut file, end, boundary, ignore, decoder)?;
        let before = if records.len() == Self::TAIL_MESSAGES {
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
            path: Some(path.to_path_buf()),
            history,
            watch_paths: Vec::new(),
            cursor,
            complete: true,
        })
    }

    fn line_boundary(file: &mut File, position: u64) -> Result<bool, String> {
        if position == 0 {
            return Ok(true);
        }
        file.seek(SeekFrom::Start(position - 1))
            .map_err(|error| error.to_string())?;
        let mut byte = [0];
        file.read_exact(&mut byte)
            .map_err(|error| error.to_string())?;
        Ok(byte[0] == b'\n')
    }

    fn identity(path: &Path, metadata: &Metadata) -> Result<String, String> {
        let created = metadata
            .created()
            .ok()
            .and_then(|time| time.duration_since(UNIX_EPOCH).ok())
            .map(|time| time.as_nanos());
        #[cfg(unix)]
        {
            let _ = path;
            Ok(format!(
                "unix:{}:{}:{created:?}",
                metadata.dev(),
                metadata.ino()
            ))
        }
        #[cfg(not(unix))]
        {
            let created = created.ok_or("native file creation identity is unavailable")?;
            let path = path.canonicalize().map_err(|error| error.to_string())?;
            Ok(format!("file:{}:{created}", path.display()))
        }
    }

    fn complete_length(file: &mut File, length: u64) -> Result<u64, String> {
        if length == 0 {
            return Ok(0);
        }
        file.seek(SeekFrom::Start(length - 1))
            .map_err(|error| error.to_string())?;
        let mut last = [0];
        file.read_exact(&mut last)
            .map_err(|error| error.to_string())?;
        if last[0] == b'\n' {
            return Ok(length);
        }
        let search_start = length.saturating_sub(PROVIDER_LINE_LIMIT as u64 + 1);
        file.seek(SeekFrom::Start(search_start))
            .map_err(|error| error.to_string())?;
        let mut trailing = Vec::new();
        file.take(length - search_start)
            .read_to_end(&mut trailing)
            .map_err(|error| error.to_string())?;
        if let Some(offset) = trailing.iter().rposition(|byte| *byte == b'\n') {
            return Ok(search_start + offset as u64 + 1);
        }
        if search_start == 0 {
            return Ok(0);
        }
        Ok(length)
    }
}
