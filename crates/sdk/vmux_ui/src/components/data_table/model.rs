#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SortDirection {
    #[default]
    Ascending,
    Descending,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SortSpec {
    pub column_id: String,
    pub direction: SortDirection,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DataTableAlign {
    #[default]
    Left,
    Center,
    Right,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataTableColumn {
    pub id: String,
    pub label: String,
    pub sortable: bool,
    pub hidden: bool,
    pub width_class: String,
    pub align: DataTableAlign,
}

impl DataTableColumn {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            sortable: false,
            hidden: false,
            width_class: "flex-1 min-w-0".to_string(),
            align: DataTableAlign::Left,
        }
    }

    pub fn sortable(mut self) -> Self {
        self.sortable = true;
        self
    }

    pub fn width(mut self, width_class: impl Into<String>) -> Self {
        self.width_class = width_class.into();
        self
    }

    pub fn align(mut self, align: DataTableAlign) -> Self {
        self.align = align;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataTableRow {
    pub id: String,
    pub cells: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DataTableQuery {
    pub filter: String,
    pub sort: Option<SortSpec>,
}
