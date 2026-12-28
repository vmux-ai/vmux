use bevy_ecs::prelude::Message;

#[derive(Message, Clone)]
pub struct OsNotify {
    pub title: String,
    pub body: String,
}
