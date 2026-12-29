use std::fs::File;
use std::io::{self, Read};

#[derive(Default)]
pub struct DataResponser {
    data: Vec<u8>,
    offset: usize,
    end_offset: usize,
    file: Option<File>,
    remaining: usize,
}

impl From<(Vec<u8>, &Option<(usize, Option<usize>)>)> for DataResponser {
    fn from((data, range): (Vec<u8>, &Option<(usize, Option<usize>)>)) -> Self {
        let (offset, end_offset) = if let Some((start, end)) = range {
            let start = (*start).min(data.len());
            let end = end.unwrap_or(data.len()).min(data.len()).max(start);
            (start, end)
        } else {
            (0, data.len())
        };
        Self {
            data,
            offset,
            end_offset,
            file: None,
            remaining: 0,
        }
    }
}

impl From<(File, usize)> for DataResponser {
    fn from((file, len): (File, usize)) -> Self {
        Self {
            data: Vec::new(),
            offset: 0,
            end_offset: 0,
            file: Some(file),
            remaining: len,
        }
    }
}

impl Read for DataResponser {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if let Some(file) = self.file.as_mut() {
            if self.remaining == 0 {
                self.file = None;
                return Ok(0);
            }
            let want = buf.len().min(self.remaining).min(256 * 1024);
            if want == 0 {
                return Ok(0);
            }
            return match file.read(&mut buf[..want]) {
                Ok(0) => {
                    self.remaining = 0;
                    Ok(0)
                }
                Ok(n) => {
                    self.remaining -= n;
                    Ok(n)
                }
                Err(_) => {
                    self.remaining = 0;
                    Ok(0)
                }
            };
        }
        if self.offset >= self.data.len() || self.offset >= self.end_offset {
            return Ok(0);
        }
        let end = self.end_offset.min(self.data.len());
        let n = buf.len().min(end.saturating_sub(self.offset));
        if n == 0 {
            return Ok(0);
        }
        buf[..n].copy_from_slice(&self.data[self.offset..self.offset + n]);
        self.offset += n;
        Ok(n)
    }
}

pub fn parse_bytes_single_range(range_header_value: &str) -> Option<(usize, Option<usize>)> {
    let ranges = parse_bytes_range(range_header_value)?;
    ranges.first().cloned()
}

fn parse_bytes_range(range_header_value: &str) -> Option<Vec<(usize, Option<usize>)>> {
    if !range_header_value.starts_with("bytes=") {
        return None;
    }
    let mut ranges = Vec::new();
    let value = range_header_value.trim_start_matches("bytes=");
    let byte_ranges = value.split(',');
    for range in byte_ranges {
        let mut split = range.split('-');
        let start = split.next()?;
        let end = split.next();
        let start = start.parse::<usize>().ok()?;
        let end = end.and_then(|e| e.parse::<usize>().ok());
        ranges.push((start, end));
    }
    Some(ranges)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn range_start_is_none_if_empty() {
        assert_eq!(parse_bytes_range(""), None);
    }

    #[test]
    fn range_only_start_offset() {
        assert_eq!(parse_bytes_range("bytes=100-"), Some(vec![(100, None)]));
    }

    #[test]
    fn range_one_bytes() {
        assert_eq!(
            parse_bytes_range("bytes=100-200"),
            Some(vec![(100, Some(200))])
        );
    }

    #[test]
    fn range_multiple_ranges() {
        assert_eq!(
            parse_bytes_range("bytes=100-200,300-400"),
            Some(vec![(100, Some(200)), (300, Some(400))])
        );
    }

    #[test]
    fn data_responser_new_with_start_and_end() {
        let data = vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10];
        let responser = DataResponser::from((data.clone(), &Some((2, Some(7)))));
        assert_eq!(responser.data, data);
        assert_eq!(responser.offset, 2);
        assert_eq!(responser.end_offset, 7);
    }
}
