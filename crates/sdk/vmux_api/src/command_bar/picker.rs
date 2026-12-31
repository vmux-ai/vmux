#[derive(Default)]
#[vmux_api::string_id]
pub struct CommandBarPicker(pub String);

impl PartialEq<str> for CommandBarPicker {
    fn eq(&self, other: &str) -> bool {
        self.0 == other
    }
}

impl PartialEq<&str> for CommandBarPicker {
    fn eq(&self, other: &&str) -> bool {
        self.0 == *other
    }
}

#[vmux_api::contract(Eq)]
pub enum CommandBarPick {
    Picker(CommandBarPicker),
    Typed {
        picker: CommandBarPicker,
        value: String,
    },
}

#[vmux_api::contract(Eq)]
pub struct CommandBarPickRow {
    pub label: String,
    pub pick: CommandBarPick,
}
