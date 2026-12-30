use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use bevy_ecs::prelude::Component;
use vmux_api::media::MediaKind;
use vmux_ecs::{TokioRuntime, TokioTaskHandle};

use crate::platform::{FileReadAtBytes, RegularReadFile};

#[derive(Clone)]
pub(crate) struct Source(Arc<RegisteredFile>);

struct RegisteredFile {
    port: u16,
    token: String,
    file: File,
    size: u64,
    mime: &'static str,
}

#[derive(Component, Default)]
pub(crate) struct VideoServer {
    pub(crate) state: Option<Result<VideoServerHandle, String>>,
    pub(crate) task: Option<TokioTaskHandle>,
}

impl Drop for VideoServer {
    fn drop(&mut self) {
        if let Some(Ok(handle)) = &self.state {
            handle.shutdown.store(true, Ordering::Release);
            let _ = TcpStream::connect((Ipv4Addr::LOCALHOST, handle.port));
        }
    }
}

#[derive(Clone)]
pub(crate) struct VideoServerHandle {
    port: u16,
    files: Arc<Mutex<HashMap<String, Weak<RegisteredFile>>>>,
    shutdown: Arc<AtomicBool>,
}

#[derive(Clone)]
pub(crate) struct VideoServerStart(pub(crate) TokioRuntime);

impl Source {
    pub(crate) fn url(&self) -> String {
        format!("http://127.0.0.1:{}/{}", self.0.port, self.0.token)
    }

    pub(crate) fn path(path: &str) -> PathBuf {
        if let Some(relative) = path.strip_prefix("~/")
            && let Some(home) = vmux_path::UserHome::current()
        {
            return PathBuf::from(home).join(relative);
        }
        PathBuf::from(path)
    }
}

impl TryFrom<VideoServerStart> for (VideoServerHandle, TokioTaskHandle) {
    type Error = io::Error;

    fn try_from(start: VideoServerStart) -> Result<Self, Self::Error> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))?;
        let port = listener.local_addr()?.port();
        let files = Arc::new(Mutex::new(HashMap::<String, Weak<RegisteredFile>>::new()));
        let shutdown = Arc::new(AtomicBool::new(false));
        let worker_files = Arc::clone(&files);
        let worker_shutdown = Arc::clone(&shutdown);
        let worker_runtime = start.0.clone();
        let join = start.0.handle.spawn_blocking(move || {
            for stream in listener.incoming().flatten() {
                if worker_shutdown.load(Ordering::Acquire) {
                    break;
                }
                let files = Arc::clone(&worker_files);
                worker_runtime.spawn_blocking(move || {
                    let mut stream = stream;
                    let _ = (|| -> io::Result<()> {
                        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
                        stream.set_write_timeout(Some(Duration::from_secs(15)))?;
                        let request = VideoRequest::try_from(&mut stream)?;
                        if request.host != format!("127.0.0.1:{port}") {
                            return write!(
                                &mut stream,
                                "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            );
                        }
                        if request.method != "GET" && request.method != "HEAD" {
                            return write!(
                                &mut stream,
                                "HTTP/1.1 405 Method Not Allowed\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            );
                        }
                        let source = files
                            .lock()
                            .unwrap_or_else(|error| error.into_inner())
                            .get(request.target.strip_prefix('/').unwrap_or_default())
                            .and_then(Weak::upgrade);
                        let Some(source) = source else {
                            return write!(
                                &mut stream,
                                "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                            );
                        };
                        ByteRange::try_from((&request, &mut stream, source.as_ref())).map(|_| ())
                    })();
                });
            }
            drop(worker_runtime);
        });
        let task = vmux_ecs::TokioTask::new(join).0;
        Ok((
            VideoServerHandle {
                port,
                files,
                shutdown,
            },
            task,
        ))
    }
}

impl TryFrom<(u16, &Path)> for Source {
    type Error = io::Error;

    fn try_from((port, path): (u16, &Path)) -> io::Result<Self> {
        let (file, size) = RegularReadFile::try_from(path)?.0;
        let mime = MediaKind::mime(&path.to_string_lossy())
            .filter(|mime| mime.starts_with("video/"))
            .ok_or_else(|| io::Error::other("unsupported video source"))?;
        let mime = if path
            .extension()
            .is_some_and(|extension| extension.eq_ignore_ascii_case("mov"))
        {
            "video/quicktime"
        } else {
            mime
        };
        Ok(Self(Arc::new(RegisteredFile {
            port,
            token: uuid::Uuid::new_v4().to_string(),
            file,
            size,
            mime,
        })))
    }
}

impl VideoServerHandle {
    pub(crate) fn open(&self, path: &Path) -> io::Result<Source> {
        let source = Source::try_from((self.port, path))?;
        let mut files = self.files.lock().unwrap_or_else(|error| error.into_inner());
        files.retain(|_, file| file.strong_count() != 0);
        files.insert(source.0.token.clone(), Arc::downgrade(&source.0));
        Ok(source)
    }
}

struct VideoRequest {
    method: String,
    target: String,
    range: Option<String>,
    host: String,
}

impl TryFrom<&mut TcpStream> for VideoRequest {
    type Error = io::Error;

    fn try_from(stream: &mut TcpStream) -> io::Result<Self> {
        let mut request = BufReader::new((&*stream).take(16 * 1024));
        let mut line = String::new();
        request.read_line(&mut line)?;
        let mut parts = line.split_whitespace();
        let method = parts.next().unwrap_or_default().to_string();
        let target = parts.next().unwrap_or_default().to_string();
        let mut range = None;
        let mut host = String::new();
        loop {
            line.clear();
            if request.read_line(&mut line)? == 0 {
                write!(
                    stream,
                    "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )?;
                return Err(io::Error::new(io::ErrorKind::InvalidData, "bad request"));
            }
            if line == "\r\n" {
                break;
            }
            let Some((name, value)) = line.split_once(':') else {
                write!(
                    stream,
                    "HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                )?;
                return Err(io::Error::new(io::ErrorKind::InvalidData, "bad request"));
            };
            if name.eq_ignore_ascii_case("range") {
                range = Some(value.trim().to_string());
            }
            if name.eq_ignore_ascii_case("host") {
                host = value.trim().to_string();
            }
        }
        Ok(VideoRequest {
            method,
            target,
            range,
            host,
        })
    }
}

impl TryFrom<(&VideoRequest, &mut TcpStream, &RegisteredFile)> for ByteRange {
    type Error = io::Error;

    fn try_from(
        (request, stream, source): (&VideoRequest, &mut TcpStream, &RegisteredFile),
    ) -> io::Result<Self> {
        let selected = if request.method == "HEAD" {
            Ok(ByteRange {
                start: 0,
                length: source.size,
                partial: false,
            })
        } else {
            ByteRange::try_from((request.range.as_deref(), source.size))
        };
        let Ok(selected) = selected else {
            write!(
                stream,
                "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                source.size
            )?;
            return Ok(ByteRange {
                start: 0,
                length: 0,
                partial: false,
            });
        };
        let status = if selected.partial {
            "206 Partial Content"
        } else {
            "200 OK"
        };
        write!(
            stream,
            "HTTP/1.1 {status}\r\nContent-Type: {}\r\nContent-Length: {}\r\nAccept-Ranges: bytes\r\nCache-Control: no-store\r\nConnection: close\r\n",
            source.mime, selected.length
        )?;
        if selected.partial {
            write!(
                stream,
                "Content-Range: bytes {}-{}/{}\r\n",
                selected.start,
                selected.start + selected.length - 1,
                source.size
            )?;
        }
        write!(stream, "\r\n")?;
        if request.method == "HEAD" {
            return Ok(selected);
        }
        let mut position = selected.start;
        let mut remaining = selected.length;
        let mut buffer = [0u8; 64 * 1024];
        while remaining > 0 {
            let capacity = remaining.min(buffer.len() as u64) as usize;
            let count =
                FileReadAtBytes::try_from((&source.file, &mut buffer[..capacity], position))?.0;
            if count == 0 {
                break;
            }
            stream.write_all(&buffer[..count])?;
            position += count as u64;
            remaining -= count as u64;
        }
        Ok(selected)
    }
}

#[derive(Debug, PartialEq)]
struct ByteRange {
    start: u64,
    length: u64,
    partial: bool,
}

impl TryFrom<(Option<&str>, u64)> for ByteRange {
    type Error = ();

    fn try_from((header, size): (Option<&str>, u64)) -> Result<Self, ()> {
        let Some(header) = header else {
            return Ok(Self {
                start: 0,
                length: size,
                partial: false,
            });
        };
        let value = header.strip_prefix("bytes=").ok_or(())?;
        let (start, end) = value.split_once('-').ok_or(())?;
        if size == 0 {
            return Err(());
        }
        let (start, end) = if start.is_empty() {
            let suffix: u64 = end.parse().map_err(|_| ())?;
            if suffix == 0 {
                return Err(());
            }
            (size.saturating_sub(suffix), size - 1)
        } else {
            let start: u64 = start.parse().map_err(|_| ())?;
            let end = if end.is_empty() {
                size - 1
            } else {
                end.parse::<u64>().map_err(|_| ())?.min(size - 1)
            };
            (start, end)
        };
        if start >= size || start > end {
            return Err(());
        }
        Ok(Self {
            start,
            length: end - start + 1,
            partial: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    struct Client(url::Url);

    impl Client {
        fn new(source: &Source) -> Self {
            Self(url::Url::parse(&source.url()).unwrap())
        }

        fn request(&self, method: &str, range: &str) -> String {
            let mut stream = TcpStream::connect(("127.0.0.1", self.0.port().unwrap())).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            stream
                .set_write_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            write!(
                stream,
                "{method} {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\n{range}\r\n",
                self.0.path(),
                self.0.port().unwrap()
            )
            .unwrap();
            let mut response = String::new();
            stream.read_to_string(&mut response).unwrap();
            response
        }
    }

    #[test]
    fn registered_video_serves_seek_ranges_and_revokes_after_drop() {
        let directory = vmux_test::TempDir::new("vmux-session-video").unwrap();
        let path = directory.path().join("clip.mov");
        fs::write(&path, b"0123456789").unwrap();
        let runtime = TokioRuntime::new();
        let (handle, task) =
            <(VideoServerHandle, TokioTaskHandle)>::try_from(VideoServerStart(runtime)).unwrap();
        let server = VideoServer {
            state: Some(Ok(handle.clone())),
            task: Some(task),
        };
        let source = handle.open(&path).unwrap();
        let client = Client::new(&source);
        let partial = client.request("GET", "Range: bytes=3-6\r\n");
        assert!(partial.starts_with("HTTP/1.1 206"));
        assert!(partial.contains("Content-Type: video/quicktime\r\n"));
        assert!(partial.contains("Content-Range: bytes 3-6/10\r\n"));
        assert!(partial.ends_with("\r\n\r\n3456"));
        assert!(
            client
                .request("GET", "Range: bytes=-2\r\n")
                .ends_with("\r\n\r\n89")
        );
        assert!(
            client
                .request("GET", "Range: bytes=10-\r\n")
                .starts_with("HTTP/1.1 416")
        );
        assert!(client.request("HEAD", "").ends_with("\r\n\r\n"));
        assert!(client.request("GET", "").ends_with("\r\n\r\n0123456789"));
        drop(source);
        assert!(client.request("GET", "").starts_with("HTTP/1.1 404"));
        drop(server);
    }

    #[test]
    fn ranges_reject_invalid_and_multiple_intervals() {
        for range in [
            "bytes=8-2",
            "bytes=-0",
            "bytes=1-3,5-8",
            "items=1-2",
            "bytes=a-2",
        ] {
            assert!(ByteRange::try_from((Some(range), 10)).is_err(), "{range}");
        }
        assert!(ByteRange::try_from((Some("bytes=0-"), 0)).is_err());
    }
}
