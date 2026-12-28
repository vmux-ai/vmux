use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, Read, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use std::str;
use std::thread;

pub(crate) fn resolve_merge_base(root: &Path) -> String {
    Command::new("git")
        .args(["merge-base", "origin/main", "HEAD"])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "origin/main".to_string())
}

pub(super) fn list_base_crate_tree(root: &Path, base_ref: &str) -> Vec<String> {
    let Ok(out) = Command::new("git")
        .args([
            "-c",
            "core.quotepath=false",
            "ls-tree",
            "-r",
            "--name-only",
            base_ref,
            "--",
            "crates",
        ])
        .current_dir(root)
        .output()
    else {
        return Vec::new();
    };
    if !out.status.success() {
        return Vec::new();
    }
    String::from_utf8(out.stdout)
        .map(|listing| listing.lines().map(str::to_string).collect())
        .unwrap_or_default()
}

pub(crate) fn read_git_blob(root: &Path, base_ref: &str, rel: &str) -> Option<String> {
    Command::new("git")
        .args(["show", &format!("{base_ref}:{rel}")])
        .current_dir(root)
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
}

pub(super) fn list_renames_since_base(root: &Path, base_ref: &str) -> BTreeMap<String, String> {
    let Ok(out) = Command::new("git")
        .args([
            "-c",
            "core.quotepath=false",
            "diff",
            "--find-renames=50%",
            "--diff-filter=R",
            "--name-status",
            "-z",
            base_ref,
        ])
        .current_dir(root)
        .output()
    else {
        return BTreeMap::new();
    };
    if !out.status.success() {
        return BTreeMap::new();
    }
    parse_git_renames_z(&out.stdout)
}

fn parse_git_renames_z(bytes: &[u8]) -> BTreeMap<String, String> {
    let mut renames = BTreeMap::new();
    let mut fields = bytes.split(|&byte| byte == 0);
    while let Some(status) = fields.next() {
        if status.is_empty() {
            continue;
        }
        let Ok(status_str) = str::from_utf8(status) else {
            break;
        };
        if !status_str.starts_with('R') {
            continue;
        }
        let (Some(old_bytes), Some(new_bytes)) = (fields.next(), fields.next()) else {
            break;
        };
        if let (Ok(old_path), Ok(new_path)) = (str::from_utf8(old_bytes), str::from_utf8(new_bytes))
        {
            renames.insert(new_path.to_string(), old_path.to_string());
        }
    }
    renames
}

#[test]
fn parse_git_renames_z_maps_new_paths_to_old_paths() {
    let raw = b"R100\0crates/sdk/vmux_old/src/a.rs\0crates/sdk/vmux_new/src/a.rs\0R075\0crates/product/foo/src/b.rs\0crates/sdk/foo/src/b.rs\0";
    let parsed = parse_git_renames_z(raw);
    assert_eq!(
        parsed,
        BTreeMap::from([
            (
                "crates/sdk/vmux_new/src/a.rs".to_string(),
                "crates/sdk/vmux_old/src/a.rs".to_string(),
            ),
            (
                "crates/sdk/foo/src/b.rs".to_string(),
                "crates/product/foo/src/b.rs".to_string(),
            ),
        ])
    );
    assert!(parse_git_renames_z(b"").is_empty());
}

pub(super) fn read_git_blobs_batch(
    root: &Path,
    base_ref: &str,
    paths: &[String],
) -> BTreeMap<String, String> {
    let mut blobs = BTreeMap::new();
    if paths.is_empty() {
        return blobs;
    }
    let Ok(mut child) = Command::new("git")
        .args(["cat-file", "--batch", "-Z"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
    else {
        return blobs;
    };
    let (Some(mut stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
        let _ = child.wait();
        return blobs;
    };
    let specs: Vec<String> = paths
        .iter()
        .map(|rel| format!("{base_ref}:{rel}"))
        .collect();
    thread::scope(|scope| {
        scope.spawn(move || {
            for spec in &specs {
                if stdin.write_all(spec.as_bytes()).is_err() || stdin.write_all(&[0]).is_err() {
                    break;
                }
            }
        });
        let mut reader = BufReader::new(stdout);
        for rel in paths {
            let mut header_bytes = Vec::new();
            if reader
                .read_until(b'\0', &mut header_bytes)
                .ok()
                .unwrap_or(0)
                == 0
            {
                break;
            }
            if header_bytes.last() == Some(&b'\0') {
                header_bytes.pop();
            }
            let Ok(header) = String::from_utf8(header_bytes) else {
                break;
            };
            if header.ends_with(" missing") {
                continue;
            }
            let Some(size_str) = header.split_whitespace().nth(2) else {
                break;
            };
            let Ok(size) = size_str.parse::<usize>() else {
                break;
            };
            let mut buf = vec![0u8; size];
            if reader.read_exact(&mut buf).is_err() {
                break;
            }
            let mut nul = [0u8; 1];
            let _ = reader.read_exact(&mut nul);
            if let Ok(text) = String::from_utf8(buf) {
                blobs.insert(rel.clone(), text);
            }
        }
    });
    let _ = child.wait();
    blobs
}
