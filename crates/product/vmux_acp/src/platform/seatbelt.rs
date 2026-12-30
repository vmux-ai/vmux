use std::path::PathBuf;

pub(crate) struct SeatbeltProfile<'a>(pub(crate) &'a [PathBuf]);

impl From<&SeatbeltProfile<'_>> for String {
    fn from(profile: &SeatbeltProfile<'_>) -> Self {
        let mut policy = String::from(
            "(version 1)\n\
             (deny default)\n\
             (allow process-exec*)\n\
             (allow process-fork)\n\
             (allow signal (target same-sandbox))\n\
             (allow sysctl-read)\n\
             (allow mach-lookup)\n\
             (allow ipc-posix-shm-read-data)\n\
             (allow file-read*)\n\
             (allow file-ioctl)\n\
             (allow file-write*\n\
             \x20   (literal \"/dev/null\")\n\
             \x20   (literal \"/dev/zero\")\n\
             \x20   (literal \"/dev/tty\")\n\
             \x20   (literal \"/dev/dtracehelper\")\n\
             \x20   (regex #\"^/dev/ttys[0-9]+$\")",
        );
        for index in 0..profile.0.len() {
            policy.push_str(&format!(
                "\n    (subpath (param \"WRITABLE_ROOT_{index}\"))"
            ));
        }
        policy.push_str(")\n");
        policy
    }
}

impl SeatbeltProfile<'_> {
    #[cfg(target_os = "macos")]
    pub(crate) const BINARY: &'static str = "/usr/bin/sandbox-exec";

    #[cfg(test)]
    pub(crate) fn policy(&self) -> String {
        String::from(self)
    }

    #[cfg(test)]
    pub(crate) fn args(&self, command: String, args: Vec<String>) -> Vec<String> {
        let mut wrapped = Vec::with_capacity(self.0.len() * 2 + args.len() + 4);
        wrapped.push("-p".to_string());
        wrapped.push(String::from(self));
        for (index, root) in self.0.iter().enumerate() {
            wrapped.push("-D".to_string());
            wrapped.push(format!("WRITABLE_ROOT_{index}={}", root.to_string_lossy()));
        }
        wrapped.push("--".to_string());
        wrapped.push(command);
        wrapped.extend(args);
        wrapped
    }
}
