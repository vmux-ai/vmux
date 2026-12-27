#[vmux_api::contract(Copy, Eq, Default)]
pub enum ConfigFormat {
    #[default]
    Ron,
    Toml,
    Json,
    Yaml,
}

#[vmux_api::contract(Eq)]
pub enum ConfigPathSegment {
    Key(String),
    Index(usize),
}

#[vmux_api::contract(Eq)]
pub enum ConfigFieldValue {
    Bool(bool),
    Integer(i64),
    Float(String),
    Text(String),
    Multiline(String),
    StringList(Vec<String>),
    Null,
}

#[vmux_api::contract(Eq)]
pub struct ConfigFieldEntry {
    pub key: String,
    pub path: Vec<ConfigPathSegment>,
    pub value: ConfigFieldValue,
}

#[vmux_api::contract(Eq)]
pub struct ConfigObjectCard {
    pub index: usize,
    pub title: String,
    pub subtitle: String,
    pub path: Vec<ConfigPathSegment>,
    pub fields: Vec<ConfigFieldEntry>,
}

#[vmux_api::contract(Eq)]
pub struct ConfigSection {
    pub id: String,
    pub title: String,
    pub path: Vec<ConfigPathSegment>,
    pub fields: Vec<ConfigFieldEntry>,
    pub items: Vec<ConfigObjectCard>,
}

#[vmux_api::contract(Default, Eq)]
pub struct FileConfigEvent {
    pub format: ConfigFormat,
    pub sections: Vec<ConfigSection>,
    pub parse_error: Option<String>,
    pub revision: u64,
}

#[vmux_api::contract(Eq)]
pub enum ConfigEditOp {
    SetBool(bool),
    SetText(String),
    SetNumber(String),
    AddListItem(String),
    RemoveListItem(usize),
    DuplicateLastItem,
    RemoveItem(usize),
}

#[vmux_api::contract(Eq)]
pub struct FileConfigEdit {
    pub path: Vec<ConfigPathSegment>,
    pub op: ConfigEditOp,
}
