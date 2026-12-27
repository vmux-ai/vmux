use std::fs::Metadata;
use std::path::PathBuf;
use std::process::Output;

use crate::execution::Failure;
use crate::storage_runtime::jobs::{
    Capture, Inspect, Payload as DxPayload, ReadDirectory, ReadFile,
};
use crate::tooling::jobs::CreateDirectory;
use vmux_job::CancelToken;

pub(crate) mod cli_jobs;
pub(crate) mod installer;
pub(crate) mod minisign;
pub(crate) mod package_jobs;

pub(crate) struct Payload<T>(pub(crate) T);

impl TryFrom<(Inspect, CancelToken)> for Payload<Option<Metadata>> {
    type Error = Failure;

    fn try_from(input: (Inspect, CancelToken)) -> Result<Self, Failure> {
        DxPayload::<Option<Metadata>>::try_from(input).map(|value| Self(value.0))
    }
}

impl TryFrom<(ReadDirectory, CancelToken)> for Payload<Vec<(PathBuf, Metadata)>> {
    type Error = Failure;

    fn try_from(input: (ReadDirectory, CancelToken)) -> Result<Self, Failure> {
        DxPayload::<Vec<(PathBuf, Metadata)>>::try_from(input).map(|value| Self(value.0))
    }
}

impl TryFrom<(ReadFile, CancelToken)> for Payload<Vec<u8>> {
    type Error = Failure;

    fn try_from(input: (ReadFile, CancelToken)) -> Result<Self, Failure> {
        DxPayload::<Vec<u8>>::try_from(input).map(|value| Self(value.0))
    }
}

impl TryFrom<(Capture, CancelToken)> for Payload<Output> {
    type Error = Failure;

    fn try_from(input: (Capture, CancelToken)) -> Result<Self, Failure> {
        DxPayload::<Output>::try_from(input).map(|value| Self(value.0))
    }
}

impl TryFrom<(CreateDirectory, CancelToken)> for Payload<()> {
    type Error = Failure;

    fn try_from(input: (CreateDirectory, CancelToken)) -> Result<Self, Failure> {
        DxPayload::<()>::try_from(input).map(|_| Self(()))
    }
}
