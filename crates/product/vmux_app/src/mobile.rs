use bevy_app::{App, Plugin};
use vmux_start::roster::RosterPlugin as StartRosterPlugin;
use vmux_team::roster::RosterPlugin as TeamRosterPlugin;

pub struct VmuxMobilePlugin;

impl Plugin for VmuxMobilePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((StartRosterPlugin, TeamRosterPlugin));
    }
}
