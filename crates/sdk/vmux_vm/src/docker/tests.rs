use super::*;
use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::thread::{self, JoinHandle};
use std::time::Instant;

struct Daemon {
    settings: crate::Settings,
    response: JoinHandle<Vec<String>>,
    _directory: vmux_test::TempDir,
}

enum Reply {
    Stalled,
    Http(String),
    Delayed(Duration, String),
}

impl Reply {
    fn delayed(self, duration: Duration) -> Self {
        match self {
            Self::Http(body) => Self::Delayed(duration, body),
            other => other,
        }
    }
}

impl Daemon {
    fn new(replies: Vec<Reply>) -> Self {
        let directory = vmux_test::TempDir::new("vm").unwrap();
        let settings = crate::Settings::from((directory.path(), directory.path()));
        let socket = crate::SettingsPaths::from(&settings).socket;
        let listener = UnixListener::bind(&socket).unwrap();
        listener.set_nonblocking(true).unwrap();
        let response = thread::spawn(move || {
            let mut requests = Vec::new();
            for reply in replies {
                let deadline = Instant::now() + Duration::from_secs(5);
                let mut stream = loop {
                    match listener.accept() {
                        Ok((stream, _)) => break stream,
                        Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                            assert!(Instant::now() < deadline, "missing Docker request");
                            thread::sleep(Duration::from_millis(10));
                        }
                        Err(error) => panic!("{error}"),
                    }
                };
                stream.set_nonblocking(false).unwrap();
                stream
                    .set_read_timeout(Some(Duration::from_secs(2)))
                    .unwrap();
                let mut request = Vec::new();
                let mut byte = [0];
                while !request.ends_with(b"\r\n\r\n") {
                    stream.read_exact(&mut byte).unwrap();
                    request.push(byte[0]);
                }
                match reply {
                    Reply::Stalled => thread::sleep(Duration::from_millis(2100)),
                    Reply::Http(reply) => stream.write_all(reply.as_bytes()).unwrap(),
                    Reply::Delayed(duration, reply) => {
                        thread::sleep(duration);
                        stream.write_all(reply.as_bytes()).unwrap();
                    }
                }
                requests.push(String::from_utf8(request).unwrap());
            }
            requests
        });
        Self {
            settings,
            response,
            _directory: directory,
        }
    }

    fn request(self) -> String {
        let mut requests = self.response.join().unwrap();
        assert_eq!(requests.len(), 1);
        requests.pop().unwrap()
    }

    fn reply(status: u16, body: &str) -> Reply {
        Reply::Http(format!(
            "HTTP/1.0 {status} OK\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        ))
    }
}

#[test]
fn inventory_requests_stopped_containers_from_the_daemon() {
    let daemon = Daemon::new(vec![Daemon::reply(200, "[]")]);
    assert!(
        Vec::<Container>::try_from(&Client::from(
            crate::SettingsPaths::from(&daemon.settings)
                .socket
                .as_path()
        ))
        .unwrap()
        .is_empty()
    );
    assert_eq!(
        daemon.request().lines().next(),
        Some("GET /containers/json?all=1 HTTP/1.0")
    );
}

#[test]
fn all_dependency_replicas_must_start_and_become_ready_before_the_service() {
    let inventory = r#"[{"Id":"aaaaaaaaaaaa","Names":["/app"],"Labels":{"com.docker.compose.project":"stack","com.docker.compose.service":"app","com.docker.compose.depends_on":"db:service_healthy:false"},"Image":"test-image","State":"created"},{"Id":"bbbbbbbbbbbb","Names":["/db-1"],"Labels":{"com.docker.compose.project":"stack","com.docker.compose.service":"db"},"Image":"test-image","State":"created"},{"Id":"cccccccccccc","Names":["/db-2"],"Labels":{"com.docker.compose.project":"stack","com.docker.compose.service":"db"},"Image":"test-image","State":"created"},{"Id":"dddddddddddd","Names":["/other-db"],"Labels":{"com.docker.compose.project":"other","com.docker.compose.service":"db"},"Image":"test-image","State":"created"}]"#;
    let healthy = r#"{"State":{"Running":true,"Status":"running","Health":{"Status":"healthy"}}}"#;
    let failed = r#"{"State":{"Running":true,"Status":"running","Health":{"Status":"unhealthy"}}}"#;
    for ready in [true, false] {
        let mut replies = vec![
            Daemon::reply(200, inventory),
            Daemon::reply(204, ""),
            Daemon::reply(204, ""),
            Daemon::reply(200, healthy),
            Daemon::reply(200, if ready { healthy } else { failed }),
        ];
        if ready {
            replies.push(Daemon::reply(204, ""));
        }
        let daemon = Daemon::new(replies);
        let result = crate::batch::Runtime::try_from((
            Client::from(
                crate::SettingsPaths::from(&daemon.settings)
                    .socket
                    .as_path(),
            ),
            ["aaaaaaaaaaaa".into()].as_slice(),
            None,
        ));
        assert_eq!(result.is_ok(), ready);
        if let Err(error) = result {
            assert!(error.to_string().contains("db-2"));
        }
        let requests = daemon.response.join().unwrap();
        let mut starts = Vec::new();
        for request in requests {
            if let Some(line) = request.lines().next()
                && line.starts_with("POST ")
            {
                starts.push(line.to_string());
            }
        }
        let expected = if ready {
            vec![
                "POST /containers/bbbbbbbbbbbb/start HTTP/1.0",
                "POST /containers/cccccccccccc/start HTTP/1.0",
                "POST /containers/aaaaaaaaaaaa/start HTTP/1.0",
            ]
        } else {
            vec![
                "POST /containers/bbbbbbbbbbbb/start HTTP/1.0",
                "POST /containers/cccccccccccc/start HTTP/1.0",
            ]
        };
        assert_eq!(starts, expected);
    }
}

#[test]
fn start_retry_waits_for_current_dependency_readiness_after_a_lost_reply() {
    let inventory = r#"[{"Id":"aaaaaaaaaaaa","Names":["/app"],"Labels":{"com.docker.compose.project":"stack","com.docker.compose.service":"app","com.docker.compose.depends_on":"db:service_healthy:false"},"Image":"test-image","State":"created"},{"Id":"bbbbbbbbbbbb","Names":["/db"],"Labels":{"com.docker.compose.project":"stack","com.docker.compose.service":"db"},"Image":"test-image","State":"created"}]"#;
    let healthy = r#"{"State":{"Running":true,"Status":"running","Health":{"Status":"healthy"}}}"#;
    let starting =
        r#"{"State":{"Running":true,"Status":"running","Health":{"Status":"starting"}}}"#;
    let daemon = Daemon::new(vec![
        Daemon::reply(200, inventory),
        Daemon::reply(204, ""),
        Daemon::reply(200, healthy),
        Reply::Http(String::new()),
        Daemon::reply(200, starting).delayed(Duration::from_millis(300)),
        Daemon::reply(200, healthy),
        Daemon::reply(304, ""),
    ]);
    crate::batch::Runtime::try_from((
        Client::from(
            crate::SettingsPaths::from(&daemon.settings)
                .socket
                .as_path(),
        ),
        ["aaaaaaaaaaaa".into()].as_slice(),
        None,
    ))
    .unwrap();
    let requests = daemon.response.join().unwrap();
    assert_eq!(
        requests[5].lines().next(),
        Some("GET /containers/bbbbbbbbbbbb/json HTTP/1.0")
    );
    assert_eq!(
        requests[6].lines().next(),
        Some("POST /containers/aaaaaaaaaaaa/start HTTP/1.0")
    );
}

#[test]
fn group_start_orders_dependencies_and_waits_for_their_health() {
    let inventory = r#"[{"Id":"aaaaaaaaaaaa","Names":["/account"],"Image":"account","State":"exited","Labels":{"com.docker.compose.project":"cloud","com.docker.compose.service":"account","com.docker.compose.depends_on":"postgres:service_healthy:true"}},{"Id":"bbbbbbbbbbbb","Names":["/postgres"],"Image":"postgres","State":"exited","Labels":{"com.docker.compose.project":"cloud","com.docker.compose.service":"postgres"}},{"Id":"cccccccccccc","Names":["/relay"],"Image":"relay","State":"exited","Labels":{"com.docker.compose.project":"cloud","com.docker.compose.service":"relay"}}]"#;
    for (healthy, temporary_read) in [(true, false), (true, true), (false, false)] {
        let readiness = if healthy {
            r#"{"State":{"Running":true,"Status":"running","Health":{"Status":"healthy"}}}"#
        } else {
            r#"{"State":{"Running":false,"Status":"exited","ExitCode":255}}"#
        };
        let mut replies = vec![Daemon::reply(200, inventory), Daemon::reply(204, "")];
        if temporary_read {
            replies.push(Reply::Stalled);
        }
        if healthy {
            replies.push(Daemon::reply(
                200,
                r#"{"State":{"Running":true,"Status":"running","Health":{"Status":"starting"}}}"#,
            ));
        }
        replies.push(Daemon::reply(200, readiness));
        if healthy {
            replies.push(Daemon::reply(204, ""));
        }
        replies.push(Daemon::reply(204, ""));
        let daemon = Daemon::new(replies);
        let result = crate::batch::Runtime::try_from((
            Client::from(
                crate::SettingsPaths::from(&daemon.settings)
                    .socket
                    .as_path(),
            ),
            [
                "aaaaaaaaaaaa".into(),
                "bbbbbbbbbbbb".into(),
                "cccccccccccc".into(),
            ]
            .as_slice(),
            None,
        ));
        assert_eq!(result.is_ok(), healthy);
        if !healthy {
            assert!(
                result
                    .unwrap_err()
                    .to_string()
                    .contains("dependency postgres")
            );
        }
        let requests = daemon.response.join().unwrap();
        let mut expected = vec![
            "GET /containers/json?all=1 HTTP/1.0",
            "POST /containers/bbbbbbbbbbbb/start HTTP/1.0",
        ];
        if temporary_read {
            expected.push("GET /containers/bbbbbbbbbbbb/json HTTP/1.0");
        }
        if healthy {
            expected.push("GET /containers/bbbbbbbbbbbb/json HTTP/1.0");
        }
        expected.push("GET /containers/bbbbbbbbbbbb/json HTTP/1.0");
        if healthy {
            expected.push("POST /containers/aaaaaaaaaaaa/start HTTP/1.0");
        }
        expected.push("POST /containers/cccccccccccc/start HTTP/1.0");
        let lines: Vec<_> = requests
            .iter()
            .map(|request| request.lines().next().unwrap())
            .collect();
        assert_eq!(lines, expected);
    }
}

#[test]
fn start_retries_a_lost_reply_and_accepts_already_running() {
    let inventory = r#"[{"Id":"aaaaaaaaaaaa","Names":["/account"],"Image":"account","State":"exited","Labels":{"com.docker.compose.project":"cloud","com.docker.compose.service":"account"}}]"#;
    let daemon = Daemon::new(vec![
        Daemon::reply(200, inventory),
        Reply::Stalled,
        Daemon::reply(304, ""),
    ]);
    crate::batch::Runtime::try_from((
        Client::from(
            crate::SettingsPaths::from(&daemon.settings)
                .socket
                .as_path(),
        ),
        ["aaaaaaaaaaaa".into()].as_slice(),
        None,
    ))
    .unwrap();
    let requests = daemon.response.join().unwrap();
    let paths: Vec<_> = requests
        .iter()
        .map(|request| request.lines().next().unwrap())
        .collect();
    assert_eq!(
        paths,
        [
            "GET /containers/json?all=1 HTTP/1.0",
            "POST /containers/aaaaaaaaaaaa/start HTTP/1.0",
            "POST /containers/aaaaaaaaaaaa/start HTTP/1.0"
        ]
    );
}

#[test]
fn single_start_includes_only_its_compose_dependencies_and_waits_for_health() {
    let inventory = r#"[{"Id":"aaaaaaaaaaaa","Names":["/account"],"Image":"account","State":"exited","Labels":{"com.docker.compose.project":"cloud","com.docker.compose.service":"account","com.docker.compose.depends_on":"postgres:service_healthy:true"}},{"Id":"cccccccccccc","Names":["/other-postgres"],"Image":"postgres","State":"exited","Labels":{"com.docker.compose.project":"a-other","com.docker.compose.service":"postgres"}},{"Id":"bbbbbbbbbbbb","Names":["/postgres"],"Image":"postgres","State":"exited","Labels":{"com.docker.compose.project":"cloud","com.docker.compose.service":"postgres"}},{"Id":"dddddddddddd","Names":["/relay"],"Image":"relay","State":"exited","Labels":{"com.docker.compose.project":"cloud","com.docker.compose.service":"relay"}}]"#;
    for healthy in [true, false] {
        let readiness = if healthy {
            r#"{"State":{"Running":true,"Status":"running","Health":{"Status":"healthy"}}}"#
        } else {
            r#"{"State":{"Running":false,"Status":"exited","ExitCode":255}}"#
        };
        let mut replies = vec![
            Daemon::reply(200, inventory),
            Daemon::reply(204, ""),
            Daemon::reply(200, readiness),
        ];
        if healthy {
            replies.push(Daemon::reply(204, ""));
        }
        let daemon = Daemon::new(replies);
        let result = crate::batch::Runtime::try_from((
            Client::from(
                crate::SettingsPaths::from(&daemon.settings)
                    .socket
                    .as_path(),
            ),
            ["aaaaaaaaaaaa".into()].as_slice(),
            None,
        ));
        assert_eq!(result.is_ok(), healthy);
        let requests = daemon.response.join().unwrap();
        let mut expected = vec![
            "GET /containers/json?all=1 HTTP/1.0",
            "POST /containers/bbbbbbbbbbbb/start HTTP/1.0",
            "GET /containers/bbbbbbbbbbbb/json HTTP/1.0",
        ];
        if healthy {
            expected.push("POST /containers/aaaaaaaaaaaa/start HTTP/1.0");
        }
        let actual: Vec<_> = requests
            .iter()
            .map(|request| request.lines().next().unwrap())
            .collect();
        assert_eq!(actual, expected);
    }
}

#[test]
fn inventory_retries_interrupted_reads_with_a_bounded_budget() {
    let daemon = Daemon::new(vec![Reply::Stalled, Daemon::reply(200, "[]")]);
    assert!(
        Vec::<Container>::try_from(&Client::from(
            crate::SettingsPaths::from(&daemon.settings)
                .socket
                .as_path()
        ))
        .unwrap()
        .is_empty()
    );
    assert_eq!(daemon.response.join().unwrap().len(), 2);
    for failures in [1, 3] {
        let mut replies = Vec::new();
        for _ in 0..failures {
            replies.push(Reply::Http(
                "HTTP/1.0 200 OK\r\nContent-Length: 2\r\n\r\n[".into(),
            ));
        }
        if failures == 1 {
            replies.push(Daemon::reply(200, "[]"));
        }
        let daemon = Daemon::new(replies);
        let result = Vec::<Container>::try_from(&Client::from(
            crate::SettingsPaths::from(&daemon.settings)
                .socket
                .as_path(),
        ));
        if failures == 1 {
            assert!(result.unwrap().is_empty());
        } else {
            assert_eq!(result.unwrap_err().kind(), io::ErrorKind::UnexpectedEof);
        }
        let requests = daemon.response.join().unwrap();
        assert_eq!(requests.len(), if failures == 1 { 2 } else { 3 });
        for request in requests {
            assert_eq!(
                request.lines().next(),
                Some("GET /containers/json?all=1 HTTP/1.0")
            );
        }
    }
}

#[test]
fn container_commands_are_idempotent_and_delete_without_removing_volumes() {
    let stop: fn(&Client, &str) -> io::Result<()> =
        |client, id| ContainerStopped::try_from((client, id)).map(|_| ());
    let restart: fn(&Client, &str) -> io::Result<()> =
        |client, id| ContainerRestarted::try_from((client, id)).map(|_| ());
    let remove: fn(&Client, &str) -> io::Result<()> =
        |client, id| ContainerRemoved::try_from((client, id)).map(|_| ());
    for (operation, status, expected) in [
        (
            stop,
            304,
            "POST /containers/eeeeeeeeeeee/stop?t=10 HTTP/1.0",
        ),
        (
            restart,
            204,
            "POST /containers/eeeeeeeeeeee/restart?t=10 HTTP/1.0",
        ),
        (
            remove,
            204,
            "DELETE /containers/eeeeeeeeeeee?force=false&v=false HTTP/1.0",
        ),
    ] {
        let daemon = Daemon::new(vec![Daemon::reply(status, "")]);
        operation(
            &Client::from(
                crate::SettingsPaths::from(&daemon.settings)
                    .socket
                    .as_path(),
            ),
            "eeeeeeeeeeee",
        )
        .unwrap();
        assert_eq!(daemon.request().lines().next(), Some(expected));
    }
}

#[test]
fn docker_logs_preserve_stdout_stderr_and_tty_text() {
    let framed = b"\x01\0\0\0\0\0\0\x04out\n\x02\0\0\0\0\0\0\x04err\n";
    assert_eq!(
        Output::try_from((framed.as_slice(), false)).unwrap().0,
        "out\nerr\n"
    );
    assert_eq!(
        Output::try_from((b"\x1b[32mhello\n".as_slice(), true))
            .unwrap()
            .0,
        "\x1b[32mhello\n"
    );
    assert_eq!(
        Output::try_from((&framed[..framed.len() - 1], false))
            .unwrap_err()
            .kind(),
        io::ErrorKind::UnexpectedEof
    );
}

#[test]
fn container_requests_refuse_path_and_query_injection_before_connecting() {
    let client = Client::from(Path::new("/missing/docker.sock"));
    for id in [
        "../other",
        "eeeeeeeeeeee?force=true",
        "eeeeeeeeeeee/start",
        "",
        "name",
    ] {
        assert_eq!(
            ContainerRemoved::try_from((&client, id))
                .err()
                .unwrap()
                .kind(),
            io::ErrorKind::InvalidInput
        );
    }
}

#[test]
fn inventory_keeps_stopped_services_and_deduplicates_forwarded_ports() {
    let body = br#"[{"Id":"eeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeeee","Names":["/stack-web-1"],"Image":"nginx:alpine","State":"exited","Status":"Exited (0)","Labels":{"com.docker.compose.project":"stack","com.docker.compose.service":"web"},"Ports":[{"PrivatePort":80,"PublicPort":8080,"Type":"tcp","IP":"0.0.0.0"},{"PrivatePort":80,"PublicPort":8080,"Type":"tcp","IP":"::"},{"PrivatePort":443,"Type":"tcp"}]}]"#;
    let entries = ContainerList::try_from(body.as_slice()).unwrap().0;
    assert_eq!(entries[0].name, "stack-web-1");
    assert_eq!(entries[0].project, "stack");
    assert_eq!(entries[0].service, "web");
    assert_eq!(entries[0].state, "exited");
    assert_eq!(
        entries[0].ports,
        vec![Port {
            host: 8080,
            guest: 80,
            protocol: "tcp".into()
        }]
    );
}
