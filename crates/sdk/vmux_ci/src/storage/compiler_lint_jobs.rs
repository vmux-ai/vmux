use std::fs;
use std::io::Read as _;
use std::path::PathBuf;
use std::sync::Arc;

use bevy_ecs::prelude::*;
use vmux_job::CancelToken;

use vmux_dx::debug::jobs::{Guard, Payload};
use vmux_dx::execution::Failure;

pub(crate) struct CompilerPayload<T>(pub(crate) T);

impl From<CompilerPayload<()>> for Payload<()> {
    fn from(_: CompilerPayload<()>) -> Self {
        Self(())
    }
}

impl From<CompilerPayload<Vec<u8>>> for Payload<Vec<u8>> {
    fn from(value: CompilerPayload<Vec<u8>>) -> Self {
        Self(value.0)
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(vmux_dx::debug::Io)]
pub(crate) struct Prepare {
    pub root: PathBuf,
}

impl TryFrom<(Prepare, CancelToken, Arc<Guard>)> for CompilerPayload<()> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (Prepare, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        let target = job.root.join(".vmux/lints");
        let directories = [
            job.root.join(".vmux"),
            target,
            job.root.join(".vmux/dylint"),
            job.root.join(".vmux/dylint/bin"),
            job.root.join(".vmux/dylint-cargo"),
            job.root.join(".vmux/dylint-drivers"),
        ];
        for directory in &directories {
            match fs::symlink_metadata(directory) {
                Ok(metadata) if !metadata.is_dir() || metadata.is_symlink() => {
                    return Err(Failure::message(
                        "Compiler tools require dedicated nonsymlink cache directories",
                    ));
                }
                Ok(_) => {
                    let canonical = fs::canonicalize(directory)
                        .map_err(|error| Failure::message(error.to_string()))?;
                    if canonical != *directory {
                        return Err(Failure::message(
                            "Compiler tools require dedicated nonsymlink cache directories",
                        ));
                    }
                }
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
                Err(error) => return Err(Failure::message(error.to_string())),
            }
        }
        for directory in &directories {
            if cancel.is_canceled() {
                return Err(Failure::message("Compiler tool preparation canceled"));
            }
            match fs::create_dir(directory) {
                Ok(()) => {}
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(Failure::message(error.to_string())),
            }
            match fs::symlink_metadata(directory) {
                Ok(metadata) if !metadata.is_dir() || metadata.is_symlink() => {
                    return Err(Failure::message(
                        "Compiler tools require dedicated nonsymlink cache directories",
                    ));
                }
                Ok(_) => {
                    let canonical = fs::canonicalize(directory)
                        .map_err(|error| Failure::message(error.to_string()))?;
                    if canonical != *directory {
                        return Err(Failure::message(
                            "Compiler tools require dedicated nonsymlink cache directories",
                        ));
                    }
                }
                Err(error) => return Err(Failure::message(error.to_string())),
            }
        }
        Ok(Self(()))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(vmux_dx::debug::Io)]
pub(crate) struct Read(pub PathBuf);

impl TryFrom<(Read, CancelToken, Arc<Guard>)> for CompilerPayload<Vec<u8>> {
    type Error = Failure;

    fn try_from((job, cancel, _guard): (Read, CancelToken, Arc<Guard>)) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Compiler metadata read canceled"));
        }
        let mut options = fs::OpenOptions::new();
        options.read(true);
        let _ = vmux_dx::platform::Nonblock::from(&mut options);
        let file = options
            .open(job.0)
            .map_err(|error| Failure::message(error.to_string()))?;
        if !file
            .metadata()
            .map_err(|error| Failure::message(error.to_string()))?
            .is_file()
        {
            return Err(Failure::message("Compiler metadata must be a regular file"));
        }
        let mut bytes = Vec::new();
        file.take(4097)
            .read_to_end(&mut bytes)
            .map_err(|error| Failure::message(error.to_string()))?;
        if bytes.len() > 4096 {
            return Err(Failure::message("Compiler lint metadata exceeds 4 KiB"));
        }
        Ok(Self(bytes))
    }
}
