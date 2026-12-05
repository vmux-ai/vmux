use std::io::{self, Read, Write};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::Path;
use std::time::Duration;

pub(crate) struct ControlSocketDriver;

impl ControlSocketDriver {
    pub(crate) fn bind(path: &Path) -> io::Result<UnixListener> {
        let listener = UnixListener::bind(path)?;
        listener.set_nonblocking(true)?;
        Ok(listener)
    }

    pub(crate) fn accept(listener: &UnixListener) -> io::Result<Option<UnixStream>> {
        match listener.accept() {
            Ok((stream, _)) => Ok(Some(stream)),
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn read_stop_frame(mut stream: UnixStream) -> io::Result<UnixStream> {
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        let mut bytes = [0; 5];
        stream.read_exact(&mut bytes)?;
        if &bytes != b"STOP\n" {
            let _ = stream.write_all(b"INVALID\n");
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "invalid VM control request",
            ));
        }
        Ok(stream)
    }

    pub(crate) fn send_stop(path: &Path) -> io::Result<()> {
        let mut stream = UnixStream::connect(path)?;
        stream.set_read_timeout(Some(Duration::from_secs(2)))?;
        stream.set_write_timeout(Some(Duration::from_secs(2)))?;
        stream.write_all(b"STOP\n")?;
        let mut reply = [0; 9];
        stream.read_exact(&mut reply)?;
        if &reply != b"STOPPING\n" {
            return Err(io::Error::other("guest refused shutdown"));
        }
        Ok(())
    }
}
