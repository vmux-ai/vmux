use std::env;
use std::io;
use std::path::PathBuf;
use std::process::ExitCode;

use vmux_vm::{EngineClient, NativeVm, NetworkProxy, Settings};

fn main() -> ExitCode {
    let invocation = match Invocation::try_from(env::args_os()) {
        Ok(invocation) => invocation,
        Err(error) => {
            eprintln!("vmux container engine: {error}");
            return ExitCode::FAILURE;
        }
    };
    let settings = if matches!(invocation.command.as_str(), "network" | "native" | "run") {
        Settings::load(&invocation.path)
    } else {
        let path = invocation.path.join("settings.ron");
        if path.exists() || invocation.path.join("settings.json").exists() {
            Settings::load(&path)
        } else {
            Ok(Settings::new(
                invocation.path.clone(),
                invocation.shared.clone(),
            ))
        }
    };
    let settings = match settings {
        Ok(settings) => settings,
        Err(error) => {
            eprintln!("vmux container engine: {error}");
            return ExitCode::FAILURE;
        }
    };
    let outcome = if invocation.command == "network" {
        invocation
            .shared
            .to_string_lossy()
            .parse::<u16>()
            .map_err(io::Error::other)
            .and_then(|ssh_port| NetworkProxy { settings, ssh_port }.run())
    } else if invocation.command == "native" {
        NativeVm::new(settings).run()
    } else if invocation.command == "run" {
        env::current_exe().and_then(|helper| {
            EngineClient::try_from((EngineClient::new(settings), helper)).map(|_| ())
        })
    } else {
        let engine = EngineClient::new(settings);
        match invocation.command.as_str() {
            "prepare" => engine.prepare(),
            "start" => env::current_exe().and_then(|helper| {
                let status = engine.start(&helper)?;
                println!("Docker ready: unix://{}", status.socket.display());
                Ok(())
            }),
            "stop" => engine.stop(),
            "status" => {
                let status = engine.status();
                println!(
                    "running={} docker_ready={} socket={} log={}",
                    status.running,
                    status.docker_ready,
                    status.socket.display(),
                    status.log.display()
                );
                Ok(())
            }
            _ => Err(io::Error::other("unknown VM command")),
        }
    };
    match outcome {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("vmux container engine: {error}");
            ExitCode::FAILURE
        }
    }
}

struct Invocation {
    command: String,
    path: PathBuf,
    shared: PathBuf,
}

impl TryFrom<env::ArgsOs> for Invocation {
    type Error = io::Error;

    fn try_from(args: env::ArgsOs) -> io::Result<Self> {
        let mut arguments = args.skip(1);
        let command = arguments
            .next()
            .and_then(|value| value.into_string().ok())
            .ok_or_else(|| {
                io::Error::other("usage: vmux_vm prepare|start|status|stop DATA_DIR [SHARED_DIR]")
            })?;
        let path = arguments
            .next()
            .map(PathBuf::from)
            .ok_or_else(|| io::Error::other("missing VM data path"))?;
        let shared = match arguments.next() {
            Some(path) => PathBuf::from(path),
            None => env::current_dir()?,
        };
        if arguments.next().is_some() {
            return Err(io::Error::other("unexpected extra argument"));
        }
        Ok(Self {
            command,
            path,
            shared,
        })
    }
}
