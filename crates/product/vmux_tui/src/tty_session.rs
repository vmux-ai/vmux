use bevy_app::{App, AppExit, Plugin, PreStartup, PreUpdate, Update};
use bevy_ecs::prelude::*;

use crate::platform::{Host, ProcessTuiEnv, TuiEnvConfig, TuiPlatform};

pub use degrade::{Ansi16Color, Ansi256Color, DegradedFrame};
pub use login_spec::{
    LoginSessionInvocation, LoginSessionSnippet, LoginSessionSpec, LoginSessionStatus,
    LoginSessionTarget, LoginSessionValidationError,
};
pub use profile::{
    BoxDrawingMode, TerminalColorProfile, TerminalEnterSequence, TerminalExitSequence,
    TtyEnvironment, TtySessionMode, TtySessionProfile, TtyTerminalModes,
};

mod degrade;
mod login_spec;
mod profile;
#[cfg(test)]
mod tests;

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TtySessionLaunchOptions {
    pub login_session_flag: bool,
    pub no_mouse_flag: bool,
    pub ascii_box_flag: bool,
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TtySignalState {
    pub terminated: bool,
    pub signal_code: Option<i32>,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct TtyTerminationSignal {
    pub code: i32,
}

#[derive(Clone, Debug, Default)]
pub struct TtySessionPlugin {
    pub login_session_flag: bool,
    pub no_mouse_flag: bool,
    pub ascii_box_flag: bool,
    pub environment: Option<TtyEnvironment>,
}

impl Plugin for TtySessionPlugin {
    fn build(&self, app: &mut App) {
        app.insert_resource(TtySessionLaunchOptions {
            login_session_flag: self.login_session_flag,
            no_mouse_flag: self.no_mouse_flag,
            ascii_box_flag: self.ascii_box_flag,
        })
        .init_resource::<TtySignalState>()
        .add_message::<TtyTerminationSignal>()
        .add_systems(PreStartup, detect)
        .add_systems(PreUpdate, poll_signals)
        .add_systems(Update, sync_login_spec);
        if let Some(env_override) = &self.environment {
            app.insert_resource(env_override.clone());
        }
    }
}

fn detect(
    launch: Res<TtySessionLaunchOptions>,
    tui_env: Option<Res<TuiEnvConfig>>,
    existing_env: Option<Res<TtyEnvironment>>,
    existing_profile: Option<Res<TtySessionProfile>>,
    mut commands: Commands,
) {
    if existing_profile.is_some() {
        return;
    }
    let env_snapshot = if let Some(existing) = existing_env {
        let mut merged = existing.clone();
        merged.login_session_flag |= launch.login_session_flag;
        merged.no_mouse_flag |= launch.no_mouse_flag;
        merged.ascii_box_flag |= launch.ascii_box_flag;
        merged
    } else {
        let process_env = tui_env
            .as_deref()
            .cloned()
            .unwrap_or_else(|| TuiEnvConfig::from(ProcessTuiEnv));
        let captured = TtyEnvironment {
            term: process_env.term,
            colorterm: process_env.colorterm,
            ssh_connection: process_env.ssh_connection,
            ssh_tty: process_env.ssh_tty,
            xdg_vtnr: process_env.xdg_vtnr,
            no_color: process_env.no_color,
            vmux_login_session: process_env.login_session,
            tty_device: Host::tty_device_path(),
            is_tty: Host::is_tty(),
            login_session_flag: launch.login_session_flag,
            no_mouse_flag: launch.no_mouse_flag,
            ascii_box_flag: launch.ascii_box_flag || process_env.ascii_box,
        };
        commands.insert_resource(captured.clone());
        captured
    };
    let profile = TtySessionProfile::from(&env_snapshot);
    commands.insert_resource(profile);
}

fn poll_signals(
    mut signal_state: ResMut<TtySignalState>,
    mut signals: MessageWriter<TtyTerminationSignal>,
    mut exits: MessageWriter<AppExit>,
) {
    if let Some(code) = Host::take_termination_signal() {
        signal_state.terminated = true;
        signal_state.signal_code = Some(code);
        signals.write(TtyTerminationSignal { code });
        exits.write(AppExit::Success);
    }
}

fn sync_login_spec(spec: Option<Res<LoginSessionSpec>>, mut commands: Commands) {
    let Some(spec) = spec else {
        return;
    };
    if !spec.is_changed() {
        return;
    }
    let result = match LoginSessionInvocation::try_from(spec.as_ref()) {
        Ok(invocation) => match LoginSessionSnippet::try_from(spec.as_ref()) {
            Ok(snippet) => Ok((invocation, snippet)),
            Err(error) => Err(error),
        },
        Err(error) => Err(error),
    };
    commands.insert_resource(LoginSessionStatus { result });
}
