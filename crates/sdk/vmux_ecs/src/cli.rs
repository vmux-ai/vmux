use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};
use std::io;
use std::sync::Arc;
use std::task::Wake;
use std::thread;

use bevy_ecs::prelude::*;

#[crate::system_set]
pub enum CliSet {
    Parse,
}

#[crate::system_set]
pub enum CliToolSet {
    Decode,
    DecodeFlush,
    Route,
    RouteFlush,
    Start,
    Poll,
    PollFlush,
    Format,
    FormatFlush,
    FormatFallback,
    FormatFallbackFlush,
    Finish,
}

#[derive(Clone, Resource)]
pub struct CliWake(pub thread::Thread);

impl CliWake {
    pub fn current() -> Self {
        Self(thread::current())
    }
}

impl Wake for CliWake {
    fn wake(self: Arc<Self>) {
        self.0.unpark();
    }
}

#[derive(Clone, Component, Debug)]
pub struct CliInvocation {
    pub command: String,
    pub arguments: BTreeMap<String, Vec<OsString>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CliArgValue<'a>(pub Option<&'a str>);

impl<'a> From<(&'a CliInvocation, &str)> for CliArgValue<'a> {
    fn from((invocation, id): (&'a CliInvocation, &str)) -> Self {
        Self(
            invocation
                .arguments
                .get(id)
                .and_then(|values| values.first())
                .and_then(|value| value.to_str()),
        )
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CliArgValues<'a>(pub Vec<&'a str>);

impl<'a> From<(&'a CliInvocation, &str)> for CliArgValues<'a> {
    fn from((invocation, id): (&'a CliInvocation, &str)) -> Self {
        Self(
            invocation
                .arguments
                .get(id)
                .map(|values| values.iter().filter_map(|value| value.to_str()).collect())
                .unwrap_or_default(),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CliArgOsValue<'a>(pub Option<&'a OsStr>);

impl<'a> From<(&'a CliInvocation, &str)> for CliArgOsValue<'a> {
    fn from((invocation, id): (&'a CliInvocation, &str)) -> Self {
        Self(
            invocation
                .arguments
                .get(id)
                .and_then(|values| values.first())
                .map(OsString::as_os_str),
        )
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CliFlag(pub bool);

impl From<(&CliInvocation, &str)> for CliFlag {
    fn from((invocation, id): (&CliInvocation, &str)) -> Self {
        Self(CliArgValue::from((invocation, id)).0 == Some("true"))
    }
}

#[derive(Component, Debug)]
pub struct CliOutcome(pub Result<u8, String>);

impl Default for CliOutcome {
    fn default() -> Self {
        Self(Ok(0))
    }
}

impl From<io::Result<i32>> for CliOutcome {
    fn from(result: io::Result<i32>) -> Self {
        Self(
            result
                .map(|code| u8::try_from(code).unwrap_or(1))
                .map_err(|error| error.to_string()),
        )
    }
}

impl From<io::Result<()>> for CliOutcome {
    fn from(result: io::Result<()>) -> Self {
        Self(result.map(|()| 0).map_err(|error| error.to_string()))
    }
}
