use std::cmp::Ordering;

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

impl SortSpec {
    pub fn toggle(current: Option<&Self>, column_id: &str) -> Option<Self> {
        match current {
            Some(spec) if spec.column_id == column_id => match spec.direction {
                SortDirection::Ascending => Some(Self {
                    column_id: column_id.to_string(),
                    direction: SortDirection::Descending,
                }),
                SortDirection::Descending => None,
            },
            _ => Some(Self {
                column_id: column_id.to_string(),
                direction: SortDirection::Ascending,
            }),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DataTableAlign {
    #[default]
    Left,
    Center,
    Right,
}

impl DataTableAlign {
    pub const fn text_class(self) -> &'static str {
        match self {
            Self::Left => "text-left",
            Self::Center => "text-center",
            Self::Right => "text-right",
        }
    }

    pub const fn justify_class(self) -> &'static str {
        match self {
            Self::Left => "justify-start",
            Self::Center => "justify-center",
            Self::Right => "justify-end",
        }
    }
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

    pub fn hidden(mut self, hidden: bool) -> Self {
        self.hidden = hidden;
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

impl DataTableQuery {
    pub fn visible_columns(
        columns: &[DataTableColumn],
        hidden_columns: &[String],
    ) -> Vec<(usize, DataTableColumn)> {
        columns
            .iter()
            .enumerate()
            .filter(|(_, col)| !col.hidden && !hidden_columns.iter().any(|id| id == &col.id))
            .map(|(idx, col)| (idx, col.clone()))
            .collect()
    }

    pub fn visible_indices(
        &self,
        columns: &[DataTableColumn],
        rows: &[DataTableRow],
    ) -> Vec<usize> {
        let needle = self.filter.trim().to_lowercase();
        let mut indices: Vec<usize> = rows
            .iter()
            .enumerate()
            .filter(|(_, row)| {
                needle.is_empty()
                    || row
                        .cells
                        .iter()
                        .any(|cell| cell.to_lowercase().contains(&needle))
            })
            .map(|(index, _)| index)
            .collect();

        if let Some(spec) = &self.sort
            && let Some(col_idx) = columns.iter().position(|col| col.id == spec.column_id)
        {
            indices.sort_by(|&a, &b| {
                let left = rows
                    .get(a)
                    .and_then(|row| row.cells.get(col_idx))
                    .map(String::as_str)
                    .unwrap_or("");
                let right = rows
                    .get(b)
                    .and_then(|row| row.cells.get(col_idx))
                    .map(String::as_str)
                    .unwrap_or("");
                let left_num = left.trim().parse::<f64>().ok().filter(|v| v.is_finite());
                let right_num = right.trim().parse::<f64>().ok().filter(|v| v.is_finite());
                let ord = match (left_num, right_num) {
                    (Some(l), Some(r)) => l.total_cmp(&r),
                    (Some(_), None) => Ordering::Less,
                    (None, Some(_)) => Ordering::Greater,
                    (None, None) => left.cmp(right),
                };
                match spec.direction {
                    SortDirection::Ascending => ord,
                    SortDirection::Descending => ord.reverse(),
                }
            });
        }
        indices
    }
}
