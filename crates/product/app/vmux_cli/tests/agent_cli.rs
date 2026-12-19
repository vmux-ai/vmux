use assert_cmd::Command;
use predicates::str::contains;

#[test]
fn domain_help_exposes_all_agent_subcommands() {
    for (domain, expected) in [
        (
            "browser",
            &[
                "navigate",
                "snapshot",
                "read-page",
                "scroll",
                "click",
                "fill",
                "press-key",
                "hover",
                "select",
                "wait-for",
                "console",
                "network",
                "eval",
                "back",
                "forward",
                "history",
                "install-extension",
            ][..],
        ),
        ("terminal", &["run", "read", "send"][..]),
        (
            "layout",
            &["read", "update", "open-page", "open-file", "select-tab"][..],
        ),
        ("project", &["select", "worktree"][..]),
        ("knowledge", &["search", "read", "write"][..]),
        ("space", &["list", "create", "rename", "delete"][..]),
        (
            "bookmark",
            &["list", "add", "remove", "pin", "unpin", "folder-create"][..],
        ),
        ("settings", &["get", "set"][..]),
        ("vault", &["status", "open"][..]),
        ("record", &["start", "stop"][..]),
        (
            "simulator",
            &["screenshot", "tap", "swipe", "type", "key", "button"][..],
        ),
        ("ui", &["list"][..]),
        ("profile", &["rename"][..]),
    ] {
        let mut cmd = Command::cargo_bin("vmux").unwrap();
        let mut assert = cmd.args([domain, "--help"]).assert().success();
        for subcommand in expected {
            assert = assert.stdout(contains(*subcommand));
        }
        assert
            .stdout(contains("--json"))
            .stdout(contains("--anchor"))
            .stdout(contains("--profile"));
    }

    for leaf in ["ask", "screenshot", "notify"] {
        let mut cmd = Command::cargo_bin("vmux").unwrap();
        cmd.args([leaf, "--help"])
            .assert()
            .success()
            .stdout(contains("--json"))
            .stdout(contains("--anchor"))
            .stdout(contains("--profile"));
    }
}

#[test]
fn ask_validates_option_count_and_inherits_vmux_anchor_from_env() {
    let mut missing_anchor = Command::cargo_bin("vmux").unwrap();
    missing_anchor
        .env_remove("VMUX_ANCHOR")
        .args(["ask", "Choose one", "A", "B", "--json"])
        .assert()
        .failure()
        .stdout(contains("\"ok\":false"))
        .stdout(contains("anchor"));

    let mut invalid_anchor = Command::cargo_bin("vmux").unwrap();
    invalid_anchor
        .env("VMUX_ANCHOR", "not-a-uuid")
        .args(["ask", "Choose one", "A", "B", "--json"])
        .assert()
        .failure()
        .stdout(contains("\"ok\":false"))
        .stdout(contains("invalid anchor process ID"));

    let mut too_few = Command::cargo_bin("vmux").unwrap();
    too_few
        .env("VMUX_ANCHOR", "00000000-0000-0000-0000-000000000001")
        .args(["ask", "Choose one", "OnlyOne", "--json"])
        .assert()
        .failure()
        .stdout(contains("requires 2 to 9 options"));
}

#[test]
fn browser_scroll_accepts_negative_delta_and_rejects_missing_direction() {
    let mut missing = Command::cargo_bin("vmux").unwrap();
    missing
        .args(["browser", "scroll", "--json"])
        .assert()
        .failure()
        .stdout(contains("requires exactly one of `to` or `delta`"));

    let mut both = Command::cargo_bin("vmux").unwrap();
    both.args([
        "browser", "scroll", "--to", "top", "--delta", "-300", "--json",
    ])
    .assert()
    .failure()
    .stdout(contains("requires exactly one of `to` or `delta`"));
}

#[test]
fn ui_without_subcommand_or_id_reports_helpful_error() {
    let mut cmd = Command::cargo_bin("vmux").unwrap();
    cmd.args(["ui", "--json"])
        .assert()
        .failure()
        .stdout(contains("vmux ui list"));
}
