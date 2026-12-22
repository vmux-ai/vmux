use std::fs::{self, DirEntry, Metadata};
#[cfg(feature = "development")]
use std::fs::{File, OpenOptions};
use std::io;
use std::path::PathBuf;

pub(crate) use vmux_job::Job;
use vmux_job::blocking::Lane;

#[derive(Clone)]
pub(crate) struct CreateDir(pub PathBuf);

impl Job for CreateDir {
    type Output = io::Result<()>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        fs::create_dir(self.0)
    }
}

#[derive(Clone)]
pub(crate) struct CreateDirAll(pub PathBuf);

impl Job for CreateDirAll {
    type Output = io::Result<()>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        fs::create_dir_all(self.0)
    }
}

#[cfg(feature = "development")]
#[derive(Clone)]
pub(crate) struct RemoveDirAll(pub PathBuf);

#[cfg(feature = "development")]
impl Job for RemoveDirAll {
    type Output = io::Result<()>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        fs::remove_dir_all(self.0)
    }
}

#[cfg(feature = "development")]
#[derive(Clone)]
pub(crate) struct Rename {
    pub from: PathBuf,
    pub to: PathBuf,
}

#[cfg(feature = "development")]
impl Job for Rename {
    type Output = io::Result<()>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        fs::rename(self.from, self.to)
    }
}

#[cfg(feature = "development")]
#[derive(Clone)]
pub(crate) struct CopyFile {
    pub from: PathBuf,
    pub to: PathBuf,
}

#[cfg(feature = "development")]
impl Job for CopyFile {
    type Output = io::Result<u64>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        fs::copy(self.from, self.to)
    }
}

#[derive(Clone)]
pub(crate) struct ReadDir(pub PathBuf);

impl Job for ReadDir {
    type Output = io::Result<Vec<io::Result<DirEntry>>>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        Ok(fs::read_dir(self.0)?.collect())
    }
}

#[cfg(feature = "development")]
#[derive(Clone)]
pub(crate) struct ReadMetadata(pub PathBuf);

#[cfg(feature = "development")]
impl Job for ReadMetadata {
    type Output = io::Result<Metadata>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        fs::metadata(self.0)
    }
}

#[derive(Clone)]
pub(crate) struct ReadSymlinkMetadata(pub PathBuf);

impl Job for ReadSymlinkMetadata {
    type Output = io::Result<Metadata>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        fs::symlink_metadata(self.0)
    }
}

#[derive(Clone)]
pub(crate) struct ReadLink(pub PathBuf);

impl Job for ReadLink {
    type Output = io::Result<PathBuf>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        fs::read_link(self.0)
    }
}

#[derive(Clone)]
pub(crate) struct HardLink {
    pub original: PathBuf,
    pub link: PathBuf,
}

impl Job for HardLink {
    type Output = io::Result<()>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        fs::hard_link(self.original, self.link)
    }
}

#[cfg(feature = "development")]
#[derive(Clone)]
pub(crate) struct OpenRead(pub PathBuf);

#[cfg(feature = "development")]
impl Job for OpenRead {
    type Output = io::Result<File>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        OpenOptions::new().read(true).open(self.0)
    }
}

#[cfg(feature = "development")]
#[derive(Clone)]
pub(crate) struct OpenAppend(pub PathBuf);

#[cfg(feature = "development")]
impl Job for OpenAppend {
    type Output = io::Result<File>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        OpenOptions::new().append(true).open(self.0)
    }
}
