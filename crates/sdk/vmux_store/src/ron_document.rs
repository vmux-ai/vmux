use std::error::Error;
use std::fmt;
use std::marker::PhantomData;
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use ron::ser::{self, PrettyConfig};
use serde::{Serialize, de::DeserializeOwned};
use vmux_path::{AtomicPublication, BoundedRegular, SecurePath};

const DEFAULT_MAX_BYTES: u64 = 4 * 1024 * 1024;

#[vmux_macro::system_set]
pub enum RonDocumentSet {
    Load,
    Save,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct RonDocumentPath(pub PathBuf);

impl From<PathBuf> for RonDocumentPath {
    fn from(path: PathBuf) -> Self {
        Self(path)
    }
}

impl From<&Path> for RonDocumentPath {
    fn from(path: &Path) -> Self {
        Self(path.to_path_buf())
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct RonDocument<T: Send + Sync + 'static>(pub T);

impl<T: Send + Sync + 'static> From<T> for RonDocument<T> {
    fn from(value: T) -> Self {
        Self(value)
    }
}

#[derive(Component, Debug, PartialEq, Eq)]
#[component(storage = "SparseSet")]
#[vmux_macro::phantom_default(clone, copy)]
pub struct RonDocumentDirty<T: Send + Sync + 'static>(PhantomData<fn() -> T>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RonDocumentError {
    Io(String),
    Decode(String),
    Encode(String),
    TooLarge { size: u64, max_bytes: u64 },
}

impl fmt::Display for RonDocumentError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(message) => write!(formatter, "RON document I/O failed: {message}"),
            Self::Decode(message) => write!(formatter, "RON document decode failed: {message}"),
            Self::Encode(message) => write!(formatter, "RON document encode failed: {message}"),
            Self::TooLarge { size, max_bytes } => {
                write!(
                    formatter,
                    "encoded RON document ({size} bytes) exceeds limit ({max_bytes} bytes)"
                )
            }
        }
    }
}

impl Error for RonDocumentError {}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub enum RonDocumentStatus {
    Loaded { existed: bool },
    Saved,
    Failed(RonDocumentError),
}

#[derive(Resource)]
struct RonDocumentRegistered<T: Send + Sync + 'static>(PhantomData<fn() -> T>);

#[derive(Component)]
struct RonDocumentPolicy<T: Send + Sync + 'static> {
    max_bytes: u64,
    private: bool,
    marker: PhantomData<fn() -> T>,
}

pub struct RonDocumentPlugin<T: Send + Sync + 'static> {
    max_bytes: u64,
    private: bool,
    marker: PhantomData<fn() -> T>,
}

impl<T: Send + Sync + 'static> Default for RonDocumentPlugin<T> {
    fn default() -> Self {
        Self {
            max_bytes: DEFAULT_MAX_BYTES,
            private: false,
            marker: PhantomData,
        }
    }
}

impl<T: Send + Sync + 'static> RonDocumentPlugin<T> {
    pub fn with_max_bytes(mut self, max_bytes: u64) -> Self {
        self.max_bytes = max_bytes;
        self
    }

    pub fn private(mut self) -> Self {
        self.private = true;
        self
    }
}

impl<T> Plugin for RonDocumentPlugin<T>
where
    T: Default + Serialize + DeserializeOwned + Send + Sync + 'static,
{
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<RonDocumentRegistered<T>>() {
            return;
        }
        app.world_mut().spawn(RonDocumentPolicy::<T> {
            max_bytes: self.max_bytes,
            private: self.private,
            marker: PhantomData,
        });
        app.insert_resource(RonDocumentRegistered::<T>(PhantomData))
            .add_systems(
                Update,
                (load_documents::<T>, ApplyDeferred)
                    .chain()
                    .in_set(RonDocumentSet::Load),
            )
            .add_systems(
                PostUpdate,
                (save_documents::<T>, ApplyDeferred)
                    .chain()
                    .in_set(RonDocumentSet::Save),
            );
    }

    fn is_unique(&self) -> bool {
        false
    }
}

fn load_documents<T>(
    policy: Single<&RonDocumentPolicy<T>>,
    mut docs: Query<
        (
            Entity,
            &RonDocumentPath,
            &mut RonDocument<T>,
            Option<&RonDocumentStatus>,
        ),
        (
            Or<(Without<RonDocumentStatus>, Changed<RonDocumentPath>)>,
            Without<RonDocumentDirty<T>>,
        ),
    >,
    mut commands: Commands,
) where
    T: Default + DeserializeOwned + Send + Sync + 'static,
{
    for (entity, path, mut document, existing_status) in &mut docs {
        if path.0.as_os_str().is_empty() {
            continue;
        }
        let raw =
            match Option::<String>::try_from(BoundedRegular(path.0.as_ref(), policy.max_bytes)) {
                Ok(raw) => raw,
                Err(error) => {
                    commands
                        .entity(entity)
                        .try_insert(RonDocumentStatus::Failed(RonDocumentError::Io(
                            error.to_string(),
                        )));
                    continue;
                }
            };
        let Some(raw) = raw else {
            if existing_status.is_some() {
                document.0 = T::default();
            }
            commands
                .entity(entity)
                .try_insert(RonDocumentStatus::Loaded { existed: false });
            continue;
        };
        match ron::from_str::<T>(&raw) {
            Ok(decoded) => {
                document.0 = decoded;
                commands
                    .entity(entity)
                    .try_insert(RonDocumentStatus::Loaded { existed: true });
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .try_insert(RonDocumentStatus::Failed(RonDocumentError::Decode(
                        error.to_string(),
                    )));
            }
        }
    }
}

fn save_documents<T>(
    policy: Single<&RonDocumentPolicy<T>>,
    docs: Populated<(Entity, &RonDocumentPath, &RonDocument<T>), With<RonDocumentDirty<T>>>,
    mut commands: Commands,
) where
    T: Serialize + Send + Sync + 'static,
{
    for (entity, path, document) in &docs {
        if path.0.as_os_str().is_empty() {
            continue;
        }
        let mut encoded = match ser::to_string_pretty(&document.0, PrettyConfig::new()) {
            Ok(encoded) => encoded,
            Err(error) => {
                commands
                    .entity(entity)
                    .try_remove::<RonDocumentDirty<T>>()
                    .try_insert(RonDocumentStatus::Failed(RonDocumentError::Encode(
                        error.to_string(),
                    )));
                continue;
            }
        };
        encoded.push('\n');
        let bytes = encoded.into_bytes();
        let size = bytes.len() as u64;
        if size > policy.max_bytes {
            commands
                .entity(entity)
                .try_remove::<RonDocumentDirty<T>>()
                .try_insert(RonDocumentStatus::Failed(RonDocumentError::TooLarge {
                    size,
                    max_bytes: policy.max_bytes,
                }));
            continue;
        }
        let write_result = if policy.private {
            AtomicPublication::from((
                path.0.as_ref(),
                bytes.as_ref(),
                SecurePath::PRIVATE_FILE_MODE,
            ))
            .result
        } else {
            AtomicPublication::from((path.0.as_ref(), bytes.as_ref())).result
        };
        match write_result {
            Ok(()) => {
                commands
                    .entity(entity)
                    .try_remove::<RonDocumentDirty<T>>()
                    .try_insert(RonDocumentStatus::Saved);
            }
            Err(error) => {
                commands
                    .entity(entity)
                    .try_remove::<RonDocumentDirty<T>>()
                    .try_insert(RonDocumentStatus::Failed(RonDocumentError::Io(
                        error.to_string(),
                    )));
            }
        }
    }
}
