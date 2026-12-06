use std::path::PathBuf;

use vmux_api::session::Message;
use vmux_session::history::Received;

pub(crate) use self::file::FileConversation;
pub(crate) use self::process::{Files, ProcessReader, read_process_response};

mod file;
mod process;

pub(crate) struct ReadResult {
    pub path: Option<PathBuf>,
    pub history: Received,
    pub watch_paths: Vec<PathBuf>,
    pub cursor: u64,
    pub complete: bool,
}

#[cfg(test)]
impl ReadResult {
    pub(crate) fn messages(&self) -> Vec<Message> {
        let mut messages = Vec::with_capacity(self.history.entries.len());
        for (_, message) in &self.history.entries {
            messages.push(message.clone());
        }
        messages
    }
}

pub(crate) trait Decoder {
    fn messages(&mut self, line: &str) -> Vec<Message>;
}
