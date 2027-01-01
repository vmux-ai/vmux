use std::path::PathBuf;

use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use uuid::Uuid;
use vmux_app::account::{
    AccountPlugin, CreateRequest, MutationCompleted, Profile, RenameRequest, Root, RootBundle,
};
use vmux_app::contract::ProfileId;
use vmux_app::ecs::{Ready, Uuid as RecordId};
use vmux_app::prelude::*;
use vmux_sdk::{DefaultPlugins, DesktopConfig, DesktopPlugin};

fn main() {
    // Open a temporary local SQLite account store and launch the Accounts UI.
    let temp = tempfile::tempdir().unwrap();
    let data_dir = temp.path().to_path_buf();

    let mut config = DesktopConfig {
        title: ("Vmux Accounts").into(),
        width: 720,
        height: 480,
        startup_page: Some(&ACCOUNTS_PAGE),
        stylesheet: Some((vmux_examples::STYLESHEET).into()),
        ..Default::default()
    };
    if std::env::var_os("VMUX_EXAMPLE_HEADLESS").is_some() {
        config.headless = true;
    }

    App::new()
        .insert_resource(AccountDemoState {
            _temp: temp,
            data_dir,
            status: String::from("Opening local SQLite store"),
        })
        .add_plugins((
            DefaultPlugins.set(DesktopPlugin::new(config)),
            AccountPlugin::default(),
            AccountDemoPlugin,
        ))
        .run();
}

static ACCOUNTS_PAGE: Page = Page {
    url: "app://feature-account/",
    component: AccountsPageView,
    title: "Accounts",
    permissions: &[
        AccountsUiState::PERMISSION,
        CreateProfileEvent::PERMISSION,
        RenameProfileEvent::PERMISSION,
    ],
    ..Page::DEFAULT
};

// Connects UI profile events to vmux_account messages and projects SQLite state back.
struct AccountDemoPlugin;

impl Plugin for AccountDemoPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiPlugin::<
            AccountsUiState,
            (CreateProfileEvent, RenameProfileEvent),
        >::default())
            .add_systems(Startup, spawn_account_root)
            .add_observer(handle_create)
            .add_observer(handle_rename)
            .add_systems(Update, (record_mutation, publish_accounts).chain());
    }
}

#[component]
fn AccountsPageView() -> Element {
    let binding = use_ui_state::<AccountsUiState>();
    let state = binding.state.read().clone();
    let mut draft = use_signal(String::new);
    rsx! {
        div { class: "min-h-screen bg-zinc-950 text-zinc-100 font-sans p-6 space-y-4",
            h1 { class: "text-xl font-semibold tracking-tight", "Vmux Accounts & Profiles (vmux_account)" }
            p { class: "text-sm text-zinc-400", "SQLite ready: {state.ready} — {state.status}" }
            div { class: "flex gap-2",
                input {
                    class: "flex-1 rounded-lg border border-zinc-700 bg-zinc-900 px-3 py-2 text-sm text-zinc-100 placeholder:text-zinc-500 focus:outline-none focus:border-blue-500",
                    value: "{draft}",
                    placeholder: "New profile name (e.g. Work)",
                    oninput: move |event| draft.set(event.value()),
                }
                button {
                    class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-4 py-2 text-sm font-medium text-white cursor-pointer",
                    onclick: move |_| {
                        let name = draft();
                        if !name.trim().is_empty() {
                            let _ = send_ui_event(&CreateProfileEvent { name });
                            draft.set(String::new());
                        }
                    },
                    "Create Profile"
                }
            }
            ul { class: "divide-y divide-zinc-800",
                for row in state.profiles {
                    li { class: "flex items-center justify-between py-2.5",
                        span { class: "text-sm", "{row.name} (dir: {row.directory})" }
                        button {
                            class: "rounded-lg bg-blue-600 hover:bg-blue-500 px-3 py-1.5 text-sm font-medium text-white cursor-pointer",
                            onclick: move |_| {
                                let _ = send_ui_event(&RenameProfileEvent {
                                    id: row.id.clone(),
                                    name: format!("{} ✓", row.name),
                                });
                            },
                            "Rename"
                        }
                    }
                }
            }
        }
    }
}

// Spawns the Root entity that triggers LocalPlugin to open the SQLite database.
fn spawn_account_root(state: Res<AccountDemoState>, mut commands: Commands) {
    commands.spawn(RootBundle::from((&state.data_dir, "personal")));
}

fn handle_create(
    trigger: On<UiEvent<CreateProfileEvent>>,
    roots: Query<Entity, With<Root>>,
    mut requests: MessageWriter<CreateRequest>,
) {
    let name = trigger.event().name.trim();
    if name.is_empty() {
        return;
    }
    let Some(root) = roots.iter().next() else {
        return;
    };
    requests.write(CreateRequest {
        root,
        operation_id: Uuid::new_v4(),
        name: name.to_string(),
    });
}

fn handle_rename(
    trigger: On<UiEvent<RenameProfileEvent>>,
    roots: Query<Entity, With<Root>>,
    mut requests: MessageWriter<RenameRequest>,
) {
    let event = trigger.event();
    let name = event.name.trim();
    if name.is_empty() {
        return;
    }
    let Ok(profile_id) = event.id.parse::<Uuid>() else {
        return;
    };
    let Some(root) = roots.iter().next() else {
        return;
    };
    requests.write(RenameRequest {
        root,
        operation_id: Uuid::new_v4(),
        profile_id,
        name: name.to_string(),
    });
}

fn record_mutation(
    mut completed: MessageReader<MutationCompleted>,
    mut state: ResMut<AccountDemoState>,
) {
    for event in completed.read() {
        state.status = match &event.result {
            Ok(_) => String::from("Committed to local SQLite store"),
            Err(error) => format!("Mutation failed: {error:?}"),
        };
    }
}

fn publish_accounts(
    roots: Query<Has<Ready>, With<Root>>,
    profiles: Query<(&RecordId, &ProfileId, &Name), With<Profile>>,
    state: Res<AccountDemoState>,
    pages: Query<Entity, (With<HostedPage>, With<UiIpcReady>)>,
    mut writer: UiStateWriter<AccountsUiState>,
) {
    let ready = roots.iter().any(|is_ready| is_ready);
    let mut rows: Vec<ProfileRow> = profiles
        .iter()
        .map(|(id, dir, name)| ProfileRow {
            id: id.0.clone(),
            directory: dir.0.clone(),
            name: name.as_str().to_string(),
        })
        .collect();
    rows.sort_by(|left, right| left.directory.cmp(&right.directory));
    writer.sync_all(
        pages,
        &AccountsUiState {
            ready,
            status: state.status.clone(),
            profiles: rows,
        },
    );
}

#[contract(Default, Eq)]
struct ProfileRow {
    id: String,
    directory: String,
    name: String,
}

#[ui_state(Default, Eq)]
struct AccountsUiState {
    ready: bool,
    status: String,
    profiles: Vec<ProfileRow>,
}

#[ui_event(Eq)]
struct CreateProfileEvent {
    name: String,
}

#[ui_event(Eq)]
struct RenameProfileEvent {
    id: String,
    name: String,
}

#[derive(Resource)]
struct AccountDemoState {
    _temp: tempfile::TempDir,
    data_dir: PathBuf,
    status: String,
}
