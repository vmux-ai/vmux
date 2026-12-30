use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;

use syn::visit::Visit;

use crate::typegen::emit::TypeScriptModule;
use crate::typegen::extract::ContractExtractor;
use crate::typegen::ty::TsType;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypegenError {
    pub source: Option<String>,
    pub message: String,
}

impl From<String> for TypegenError {
    fn from(message: String) -> Self {
        Self {
            source: None,
            message,
        }
    }
}

impl fmt::Display for TypegenError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.source {
            Some(source) => write!(f, "{source}: {}", self.message),
            None => f.write_str(&self.message),
        }
    }
}

impl Error for TypegenError {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SourceUnit {
    pub name: String,
    pub source: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SourceBatch {
    pub units: Vec<SourceUnit>,
}

impl SourceBatch {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_source(mut self, name: impl Into<String>, source: impl Into<String>) -> Self {
        self.units.push(SourceUnit {
            name: name.into(),
            source: source.into(),
        });
        self
    }
}

impl From<Vec<SourceUnit>> for SourceBatch {
    fn from(units: Vec<SourceUnit>) -> Self {
        Self { units }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ContractSchema {
    pub types: BTreeMap<String, ContractType>,
    pub ui_events: BTreeMap<String, UiEventEntry>,
    pub ui_states: BTreeMap<String, UiStateEntry>,
}

impl ContractSchema {
    pub fn emit_typescript(&self) -> String {
        TypeScriptModule::from(self).content
    }
}

impl TryFrom<&str> for ContractSchema {
    type Error = TypegenError;

    fn try_from(source: &str) -> Result<Self, Self::Error> {
        let file = syn::parse_file(source)
            .map_err(|error| TypegenError::from(format!("failed to parse Rust source: {error}")))?;
        Self::try_from(&file)
    }
}

impl TryFrom<&syn::File> for ContractSchema {
    type Error = TypegenError;

    fn try_from(file: &syn::File) -> Result<Self, Self::Error> {
        let mut extractor = ContractExtractor::default();
        extractor.visit_file(file);
        if let Some(error) = extractor.error.take() {
            return Err(error);
        }
        Ok(extractor.schema)
    }
}

impl TryFrom<&SourceBatch> for ContractSchema {
    type Error = TypegenError;

    fn try_from(batch: &SourceBatch) -> Result<Self, Self::Error> {
        let mut extractor = ContractExtractor::default();
        for unit in &batch.units {
            let file = syn::parse_file(&unit.source).map_err(|error| TypegenError {
                source: Some(unit.name.clone()),
                message: format!("failed to parse source: {error}"),
            })?;
            extractor.visit_file(&file);
            if let Some(error) = extractor.error.take() {
                return Err(TypegenError {
                    source: Some(unit.name.clone()),
                    message: error.message,
                });
            }
        }
        Ok(extractor.schema)
    }
}

impl TryFrom<SourceBatch> for ContractSchema {
    type Error = TypegenError;

    fn try_from(batch: SourceBatch) -> Result<Self, Self::Error> {
        Self::try_from(&batch)
    }
}

impl fmt::Display for ContractSchema {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&TypeScriptModule::from(self).content)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContractType {
    pub name: String,
    pub type_params: Vec<String>,
    pub body: TypeBody,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TypeBody {
    Interface(StructShape),
    Alias(TsType),
    Union(Vec<TsType>),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct StructShape {
    pub fields: Vec<FieldDef>,
    pub flattened: Vec<TsType>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FieldDef {
    pub name: String,
    pub ty: TsType,
    pub optional: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiEventEntry {
    pub id: String,
    pub type_name: String,
    pub is_unit: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UiStateEntry {
    pub id: String,
    pub type_name: String,
    pub patch_type: Option<String>,
}
