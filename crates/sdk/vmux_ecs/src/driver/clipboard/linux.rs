use tracing::warn;

use std::io::Write;
use std::process::{Command, Stdio};

impl super::Clipboard {
    pub fn write_blocking(text: &str) -> bool {
        let candidates: &[(&str, &[&str])] = &[
            ("/usr/bin/wl-copy", &[]),
            ("/usr/bin/xclip", &["-selection", "clipboard"]),
        ];
        for (bin, args) in candidates {
            if std::path::Path::new(bin).exists() {
                match Command::new(bin)
                    .args(*args)
                    .stdin(Stdio::piped())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn()
                {
                    Ok(mut child) => {
                        if let Some(mut stdin) = child.stdin.take() {
                            let _ = stdin.write_all(text.as_bytes());
                        }
                        if child.wait().is_ok_and(|status| status.success()) {
                            return true;
                        }
                        warn!("{bin} exited with non-zero status");
                    }
                    Err(e) => warn!("{bin} failed: {e}"),
                }
            }
        }
        warn!("no clipboard helper found (need wl-copy or xclip)");
        false
    }

    pub fn read_text() -> Option<String> {
        let candidates: &[(&str, &[&str])] = &[
            ("/usr/bin/wl-paste", &[]),
            ("/usr/bin/xclip", &["-selection", "clipboard", "-o"]),
        ];
        for (bin, args) in candidates {
            if std::path::Path::new(bin).exists()
                && let Ok(output) = Command::new(bin).args(*args).output()
                && output.status.success()
            {
                return Some(String::from_utf8_lossy(&output.stdout).into_owned());
            }
        }
        None
    }

    pub fn has_image() -> bool {
        false
    }

    pub fn read_image_png() -> Option<Vec<u8>> {
        None
    }

    pub fn read_image_tiff() -> Option<Vec<u8>> {
        None
    }

    pub fn image_file_path() -> Option<String> {
        None
    }
}
