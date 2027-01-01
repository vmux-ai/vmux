use std::path::Path;

use super::TerminalSandboxSpec;
use super::seatbelt::SeatbeltProfile;
use crate::transport::sandbox::{SandboxFailure, SandboxWrapped};

impl TryFrom<TerminalSandboxSpec<'_>> for SandboxWrapped {
    type Error = SandboxFailure;

    fn try_from(spec: TerminalSandboxSpec<'_>) -> Result<Self, SandboxFailure> {
        if !Path::new(SeatbeltProfile::BINARY).is_file() {
            return Err(SandboxFailure::ApplyFailed(format!(
                "{} not found",
                SeatbeltProfile::BINARY
            )));
        }
        let profile = SeatbeltProfile(spec.writable_roots);
        let mut args = Vec::with_capacity(spec.writable_roots.len() * 2 + spec.args.len() + 4);
        args.push("-p".to_string());
        args.push(String::from(&profile));
        for (index, root) in spec.writable_roots.iter().enumerate() {
            args.push("-D".to_string());
            args.push(format!("WRITABLE_ROOT_{index}={}", root.to_string_lossy()));
        }
        args.push("--".to_string());
        args.push(spec.command);
        args.extend(spec.args);
        Ok(Self {
            command: SeatbeltProfile::BINARY.to_string(),
            args,
        })
    }
}
