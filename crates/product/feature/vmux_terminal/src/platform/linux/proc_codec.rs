use std::error::Error;
use std::fmt;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum ProcParseError {
    EmptyInput,
    MissingCommDelimiter,
    MissingField(&'static str),
    InvalidNumber(&'static str),
    InvalidState,
    InvalidStatusFormat,
}

impl fmt::Display for ProcParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => f.write_str("empty proc input"),
            Self::MissingCommDelimiter => f.write_str("missing comm delimiter in /proc/<pid>/stat"),
            Self::MissingField(field) => write!(f, "missing proc field `{field}`"),
            Self::InvalidNumber(field) => write!(f, "invalid numeric proc field `{field}`"),
            Self::InvalidState => f.write_str("invalid process state in /proc/<pid>/stat"),
            Self::InvalidStatusFormat => f.write_str("invalid /proc/<pid>/status format"),
        }
    }
}

impl Error for ProcParseError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ProcStat {
    pub(super) pid: u32,
    pub(super) comm: String,
    pub(super) state: char,
    pub(super) ppid: u32,
    pub(super) utime: u64,
    pub(super) stime: u64,
    pub(super) starttime: u64,
    pub(super) rss_pages: u64,
}

impl TryFrom<&str> for ProcStat {
    type Error = ProcParseError;

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        let trimmed = input.trim();
        if trimmed.is_empty() {
            return Err(ProcParseError::EmptyInput);
        }
        let (pid_raw, after_open) = trimmed
            .split_once('(')
            .ok_or(ProcParseError::MissingCommDelimiter)?;
        let (comm, after_close) = after_open
            .rsplit_once(')')
            .ok_or(ProcParseError::MissingCommDelimiter)?;
        let pid = pid_raw
            .trim()
            .parse::<u32>()
            .map_err(|_| ProcParseError::InvalidNumber("pid"))?;
        let comm = comm.to_string();
        let fields: Vec<&str> = after_close.split_whitespace().collect();
        let state_raw = fields
            .first()
            .copied()
            .ok_or(ProcParseError::MissingField("state"))?;
        let mut chars = state_raw.chars();
        let state = chars.next().ok_or(ProcParseError::InvalidState)?;
        if chars.next().is_some() {
            return Err(ProcParseError::InvalidState);
        }
        let ppid = fields
            .get(1)
            .ok_or(ProcParseError::MissingField("ppid"))?
            .parse::<u32>()
            .map_err(|_| ProcParseError::InvalidNumber("ppid"))?;
        let utime = fields
            .get(11)
            .ok_or(ProcParseError::MissingField("utime"))?
            .parse::<u64>()
            .map_err(|_| ProcParseError::InvalidNumber("utime"))?;
        let stime = fields
            .get(12)
            .ok_or(ProcParseError::MissingField("stime"))?
            .parse::<u64>()
            .map_err(|_| ProcParseError::InvalidNumber("stime"))?;
        let starttime = fields
            .get(19)
            .ok_or(ProcParseError::MissingField("starttime"))?
            .parse::<u64>()
            .map_err(|_| ProcParseError::InvalidNumber("starttime"))?;
        let rss_raw = fields
            .get(21)
            .ok_or(ProcParseError::MissingField("rss"))?
            .parse::<i64>()
            .map_err(|_| ProcParseError::InvalidNumber("rss"))?;
        let rss_pages = u64::try_from(rss_raw).unwrap_or(0);
        Ok(Self {
            pid,
            comm,
            state,
            ppid,
            utime,
            stime,
            starttime,
            rss_pages,
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ProcCmdline {
    pub(super) args: Vec<String>,
}

impl TryFrom<&str> for ProcCmdline {
    type Error = ProcParseError;

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        let trimmed = input.trim_end_matches('\0');
        if trimmed.is_empty() {
            return Ok(Self { args: Vec::new() });
        }
        let args = trimmed.split('\0').map(str::to_string).collect();
        Ok(Self { args })
    }
}

impl TryFrom<&[u8]> for ProcCmdline {
    type Error = ProcParseError;

    fn try_from(input: &[u8]) -> Result<Self, Self::Error> {
        let end = input
            .iter()
            .rposition(|&byte| byte != 0)
            .map_or(0, |index| index + 1);
        if end == 0 {
            return Ok(Self { args: Vec::new() });
        }
        let args = input[..end]
            .split(|&byte| byte == 0)
            .map(|part| String::from_utf8_lossy(part).into_owned())
            .collect();
        Ok(Self { args })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ProcStatus {
    pub(super) ppid: Option<u32>,
    pub(super) uid: Option<u32>,
    pub(super) vm_rss_bytes: Option<u64>,
}

impl TryFrom<&str> for ProcStatus {
    type Error = ProcParseError;

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        if input.trim().is_empty() {
            return Err(ProcParseError::EmptyInput);
        }
        let mut saw_entry = false;
        let mut ppid = None;
        let mut uid = None;
        let mut vm_rss_bytes = None;
        for line in input.lines() {
            let line = line.trim();
            if line.is_empty() {
                continue;
            }
            let Some((key, raw_value)) = line.split_once(':') else {
                return Err(ProcParseError::InvalidStatusFormat);
            };
            saw_entry = true;
            let value = raw_value.trim();
            match key.trim() {
                "PPid" => {
                    let token = value
                        .split_whitespace()
                        .next()
                        .ok_or(ProcParseError::InvalidNumber("PPid"))?;
                    ppid = Some(
                        token
                            .parse::<u32>()
                            .map_err(|_| ProcParseError::InvalidNumber("PPid"))?,
                    );
                }
                "Uid" => {
                    let token = value
                        .split_whitespace()
                        .next()
                        .ok_or(ProcParseError::InvalidNumber("Uid"))?;
                    uid = Some(
                        token
                            .parse::<u32>()
                            .map_err(|_| ProcParseError::InvalidNumber("Uid"))?,
                    );
                }
                "VmRSS" => {
                    let mut parts = value.split_whitespace();
                    let amount = parts
                        .next()
                        .ok_or(ProcParseError::InvalidNumber("VmRSS"))?
                        .parse::<u64>()
                        .map_err(|_| ProcParseError::InvalidNumber("VmRSS"))?;
                    let multiplier: u64 = match parts.next() {
                        Some("kB" | "KB") => 1024,
                        Some("mB" | "MB") => 1024 * 1024,
                        Some("gB" | "GB") => 1024 * 1024 * 1024,
                        Some("B") | None => 1,
                        Some(_) => return Err(ProcParseError::InvalidNumber("VmRSS")),
                    };
                    vm_rss_bytes = Some(amount.saturating_mul(multiplier));
                }
                _ => {}
            }
        }
        if !saw_entry {
            return Err(ProcParseError::InvalidStatusFormat);
        }
        Ok(Self {
            ppid,
            uid,
            vm_rss_bytes,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ProcUptime {
    pub(super) seconds: u64,
}

impl TryFrom<&str> for ProcUptime {
    type Error = ProcParseError;

    fn try_from(input: &str) -> Result<Self, Self::Error> {
        let token = input
            .split_whitespace()
            .next()
            .ok_or(ProcParseError::EmptyInput)?;
        let value = token
            .parse::<f64>()
            .map_err(|_| ProcParseError::InvalidNumber("uptime"))?;
        if !value.is_finite() || value < 0.0 {
            return Err(ProcParseError::InvalidNumber("uptime"));
        }
        Ok(Self {
            seconds: value as u64,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stat_line(pid: u32, comm: &str, state: &str, ppid: u32, utime: u64, stime: u64) -> String {
        format!(
            "{pid} ({comm}) {state} {ppid} 10 10 0 -1 4194304 100 0 0 0 {utime} {stime} 0 0 20 0 4 0 50000 12345678 1024 18446744073709551615"
        )
    }

    #[test]
    fn stat_parses_comm_with_spaces_and_nested_parentheses() {
        for comm in ["vmux_desktop", "Web Content", "(foo) bar)", "a (b) (c) d"] {
            let line = stat_line(4242, comm, "S", 1000, 120, 35);
            let parsed = ProcStat::try_from(line.as_str()).expect("valid stat");
            assert_eq!(parsed.pid, 4242);
            assert_eq!(parsed.comm, comm);
            assert_eq!(parsed.state, 'S');
            assert_eq!(parsed.ppid, 1000);
            assert_eq!(parsed.utime, 120);
            assert_eq!(parsed.stime, 35);
            assert_eq!(parsed.starttime, 50_000);
            assert_eq!(parsed.rss_pages, 1024);
        }
    }

    #[test]
    fn stat_clamps_negative_rss_and_rejects_malformed_lines() {
        let negative_rss = "77 (worker) R 1 1 1 0 -1 0 0 0 0 0 1 2 0 0 20 0 1 0 99 0 -5";
        let parsed = ProcStat::try_from(negative_rss).expect("negative rss clamps to zero");
        assert_eq!(parsed.rss_pages, 0);

        assert_eq!(ProcStat::try_from(""), Err(ProcParseError::EmptyInput));
        assert_eq!(
            ProcStat::try_from("42 no_parens S 1"),
            Err(ProcParseError::MissingCommDelimiter)
        );
        assert_eq!(
            ProcStat::try_from("42 )backwards( S 1"),
            Err(ProcParseError::MissingCommDelimiter)
        );
        assert_eq!(
            ProcStat::try_from("42 (short) S 1 2 3"),
            Err(ProcParseError::MissingField("utime"))
        );
        assert_eq!(
            ProcStat::try_from(
                "42 (badstate) RUN 1 2 3 4 5 6 7 8 9 10 11 12 13 14 15 16 17 18 19 20 21"
            ),
            Err(ProcParseError::InvalidState)
        );
    }

    #[test]
    fn cmdline_parses_nul_delimited_argv_and_empty_inputs() {
        assert_eq!(
            ProcCmdline::try_from("/usr/bin/vmux_desktop\0--profile\0dev\0")
                .unwrap()
                .args,
            vec!["/usr/bin/vmux_desktop", "--profile", "dev"]
        );
        assert_eq!(
            ProcCmdline::try_from("cmd\0\0arg\0").unwrap().args,
            vec!["cmd", "", "arg"]
        );
        assert_eq!(
            ProcCmdline::try_from("cmd\0arg").unwrap().args,
            vec!["cmd", "arg"]
        );
        assert!(ProcCmdline::try_from("").unwrap().args.is_empty());
        assert!(ProcCmdline::try_from("\0\0").unwrap().args.is_empty());

        let non_utf8 = b"/opt/vmux\0--\xff\0";
        let parsed = ProcCmdline::try_from(non_utf8.as_slice()).unwrap();
        assert_eq!(parsed.args.len(), 2);
        assert_eq!(parsed.args[0], "/opt/vmux");
        assert!(parsed.args[1].contains('\u{FFFD}'));
    }

    #[test]
    fn status_parses_vm_rss_ppid_and_uid_and_rejects_corrupt_values() {
        let raw = "Name:\tvmux_service\nState:\tS (sleeping)\nPid:\t300\nPPid:\t1\nUid:\t1000\t1000\t1000\t1000\nVmRSS:\t   4096 kB\n";
        let status = ProcStatus::try_from(raw).expect("valid status");
        assert_eq!(status.ppid, Some(1));
        assert_eq!(status.uid, Some(1000));
        assert_eq!(status.vm_rss_bytes, Some(4096 * 1024));

        let megabytes = "PPid:\t20\nVmRSS:\t12 mB\n";
        assert_eq!(
            ProcStatus::try_from(megabytes).unwrap().vm_rss_bytes,
            Some(12 * 1024 * 1024)
        );

        assert_eq!(ProcStatus::try_from("   "), Err(ProcParseError::EmptyInput));
        assert_eq!(
            ProcStatus::try_from("not a key value line"),
            Err(ProcParseError::InvalidStatusFormat)
        );
        assert_eq!(
            ProcStatus::try_from("VmRSS:\tabc kB\n"),
            Err(ProcParseError::InvalidNumber("VmRSS"))
        );
        assert_eq!(
            ProcStatus::try_from("VmRSS:\t10 bananas\n"),
            Err(ProcParseError::InvalidNumber("VmRSS"))
        );
        assert_eq!(
            ProcStatus::try_from("PPid:\txyz\n"),
            Err(ProcParseError::InvalidNumber("PPid"))
        );
        assert_eq!(
            ProcStatus::try_from("Uid:\txyz\n"),
            Err(ProcParseError::InvalidNumber("Uid"))
        );
    }

    #[test]
    fn uptime_parses_seconds_and_rejects_invalid_values() {
        assert_eq!(
            ProcUptime::try_from("12345.67 98765.43\n").unwrap().seconds,
            12_345
        );
        assert_eq!(ProcUptime::try_from("0.00 0.00").unwrap().seconds, 0);
        assert_eq!(ProcUptime::try_from(""), Err(ProcParseError::EmptyInput));
        assert_eq!(
            ProcUptime::try_from("-10.0 0.0"),
            Err(ProcParseError::InvalidNumber("uptime"))
        );
        assert_eq!(
            ProcUptime::try_from("NaN 0.0"),
            Err(ProcParseError::InvalidNumber("uptime"))
        );
    }
}
