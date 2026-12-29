use syn::visit::{self, Visit};
use syn::{Field, Fields, GenericParam, Generics, ItemEnum, ItemMod, ItemStruct};

use crate::typegen::attrs::{
    CfgGuard, ContainerAttrs, EnumTagging, FieldAttrs, VariantAttrs, VariantsMeta,
};
use crate::typegen::case::CaseConvention;
use crate::typegen::schema::{
    ContractSchema, ContractType, FieldDef, StructShape, TypeBody, TypegenError, UiEventEntry,
    UiStateEntry,
};
use crate::typegen::ty::TsType;

#[derive(Default)]
pub(crate) struct ContractExtractor {
    pub(crate) schema: ContractSchema,
    pub(crate) error: Option<TypegenError>,
}

impl ContractExtractor {
    pub(crate) fn extract_file(&mut self, file: &syn::File) -> Result<(), TypegenError> {
        self.visit_file(file);
        if let Some(error) = self.error.take() {
            return Err(error);
        }
        Ok(())
    }
}

impl<'ast> Visit<'ast> for ContractExtractor {
    fn visit_item_mod(&mut self, node: &'ast ItemMod) {
        if self.error.is_some() || CfgGuard::from(node.attrs.as_slice()).is_test_only {
            return;
        }
        visit::visit_item_mod(self, node);
    }

    fn visit_item_struct(&mut self, node: &'ast ItemStruct) {
        if self.error.is_some() {
            return;
        }
        match ExtractedItems::try_from(node) {
            Ok(extracted) => {
                for item in extracted.types {
                    self.schema.types.insert(item.name.clone(), item);
                }
                for event in extracted.ui_events {
                    self.schema.ui_events.insert(event.id.clone(), event);
                }
                for state in extracted.ui_states {
                    self.schema.ui_states.insert(state.id.clone(), state);
                }
            }
            Err(error) => self.error = Some(error),
        }
    }

    fn visit_item_enum(&mut self, node: &'ast ItemEnum) {
        if self.error.is_some() {
            return;
        }
        match ExtractedItems::try_from(node) {
            Ok(extracted) => {
                for item in extracted.types {
                    self.schema.types.insert(item.name.clone(), item);
                }
                for event in extracted.ui_events {
                    self.schema.ui_events.insert(event.id.clone(), event);
                }
                for state in extracted.ui_states {
                    self.schema.ui_states.insert(state.id.clone(), state);
                }
            }
            Err(error) => self.error = Some(error),
        }
    }
}

#[derive(Default)]
struct ExtractedItems {
    types: Vec<ContractType>,
    ui_events: Vec<UiEventEntry>,
    ui_states: Vec<UiStateEntry>,
}

impl TryFrom<&ItemStruct> for ExtractedItems {
    type Error = TypegenError;

    fn try_from(item: &ItemStruct) -> Result<Self, Self::Error> {
        let attrs = ContainerAttrs::try_from(item.attrs.as_slice())?;
        if !attrs.should_extract() {
            return Ok(Self::default());
        }
        let name = item.ident.to_string();
        let type_params = GenericParamList::from(&item.generics).names;
        let body = TypeBody::try_from(StructBodyInput {
            rename_all: attrs.rename_all,
            transparent: attrs.transparent,
            fields: &item.fields,
        })?;
        let is_unit = matches!(item.fields, Fields::Unit);
        let mut extracted = Self::default();
        extracted.types.push(ContractType {
            name: name.clone(),
            type_params,
            body,
        });
        if let Some(event) = attrs.ui_event {
            let id = event
                .explicit_id
                .unwrap_or_else(|| CaseConvention::inferred_event_id(&name, event.version));
            extracted.ui_events.push(UiEventEntry {
                id,
                type_name: name.clone(),
                is_unit,
            });
        }
        if let Some(state) = attrs.ui_state {
            let id = state
                .explicit_id
                .unwrap_or_else(|| CaseConvention::inferred_event_id(&name, state.version));
            extracted.ui_states.push(UiStateEntry {
                id,
                type_name: name,
                patch_type: state.patch_type,
            });
        }
        Ok(extracted)
    }
}

impl TryFrom<&ItemEnum> for ExtractedItems {
    type Error = TypegenError;

    fn try_from(item: &ItemEnum) -> Result<Self, Self::Error> {
        let attrs = ContainerAttrs::try_from(item.attrs.as_slice())?;
        if !attrs.should_extract() {
            return Ok(Self::default());
        }
        let name = item.ident.to_string();
        let type_params = GenericParamList::from(&item.generics).names;
        let body = TypeBody::try_from(EnumBodyInput {
            tagging: &attrs.tagging,
            rename_all: attrs.rename_all,
            rename_all_fields: attrs.rename_all_fields,
            item,
        })?;
        let mut extracted = Self::default();
        extracted.types.push(ContractType {
            name: name.clone(),
            type_params,
            body,
        });
        if let Some(event) = attrs.ui_event {
            let id = event
                .explicit_id
                .unwrap_or_else(|| CaseConvention::inferred_event_id(&name, event.version));
            extracted.ui_events.push(UiEventEntry {
                id,
                type_name: name.clone(),
                is_unit: false,
            });
        }
        if let Some(variants_meta) = attrs.ui_event_variants {
            let expanded = Self::try_from(VariantRequestInput {
                stem: name.strip_suffix("Operation").unwrap_or(&name).to_string(),
                meta: variants_meta,
                item,
            })?;
            extracted.types.extend(expanded.types);
            extracted.ui_events.extend(expanded.ui_events);
        }
        Ok(extracted)
    }
}

struct GenericParamList {
    names: Vec<String>,
}

impl From<&Generics> for GenericParamList {
    fn from(generics: &Generics) -> Self {
        let mut names = Vec::new();
        for param in &generics.params {
            if let GenericParam::Type(ty_param) = param {
                names.push(ty_param.ident.to_string());
            }
        }
        Self { names }
    }
}

struct VariantRequestInput<'a> {
    stem: String,
    meta: VariantsMeta,
    item: &'a ItemEnum,
}

impl TryFrom<VariantRequestInput<'_>> for ExtractedItems {
    type Error = TypegenError;

    fn try_from(input: VariantRequestInput<'_>) -> Result<Self, Self::Error> {
        let mut extracted = Self::default();
        for variant in &input.item.variants {
            let request_name = format!("{}{}Request", input.stem, variant.ident);
            let mut fields: Vec<&Field> = input.meta.shared_fields.iter().collect();
            if let Fields::Named(named) = &variant.fields {
                fields.extend(named.named.iter());
            }
            let shape = StructShape::try_from(NamedFieldsInput {
                rename_all: None,
                fields,
            })?;
            let id = CaseConvention::inferred_event_id(&request_name, input.meta.version);
            extracted.types.push(ContractType {
                name: request_name.clone(),
                type_params: Vec::new(),
                body: TypeBody::Interface(shape),
            });
            extracted.ui_events.push(UiEventEntry {
                id,
                type_name: request_name,
                is_unit: false,
            });
        }
        Ok(extracted)
    }
}

struct StructBodyInput<'a> {
    rename_all: Option<CaseConvention>,
    transparent: bool,
    fields: &'a Fields,
}

impl TryFrom<StructBodyInput<'_>> for TypeBody {
    type Error = TypegenError;

    fn try_from(input: StructBodyInput<'_>) -> Result<Self, Self::Error> {
        match input.fields {
            Fields::Unit => Ok(Self::Alias(TsType::Null)),
            Fields::Unnamed(unnamed) => {
                let mut types = Vec::new();
                for field in &unnamed.unnamed {
                    let field_attrs = FieldAttrs::try_from(field.attrs.as_slice())?;
                    if field_attrs.skip {
                        continue;
                    }
                    types.push(TsType::from(&field.ty));
                }
                match types.len() {
                    0 => Ok(Self::Alias(TsType::Null)),
                    1 => Ok(Self::Alias(types.remove(0))),
                    _ => Ok(Self::Alias(TsType::Tuple(types))),
                }
            }
            Fields::Named(named) => {
                let shape = StructShape::try_from(NamedFieldsInput {
                    rename_all: input.rename_all,
                    fields: named.named.iter().collect(),
                })?;
                if input.transparent && shape.flattened.is_empty() && shape.fields.len() == 1 {
                    return Ok(Self::Alias(shape.fields[0].ty.clone()));
                }
                Ok(Self::Interface(shape))
            }
        }
    }
}

struct NamedFieldsInput<'a> {
    rename_all: Option<CaseConvention>,
    fields: Vec<&'a Field>,
}

impl TryFrom<NamedFieldsInput<'_>> for StructShape {
    type Error = TypegenError;

    fn try_from(input: NamedFieldsInput<'_>) -> Result<Self, Self::Error> {
        let mut shape = Self::default();
        for field in input.fields {
            let field_attrs = FieldAttrs::try_from(field.attrs.as_slice())?;
            if field_attrs.skip {
                continue;
            }
            let ty = TsType::from(&field.ty);
            if field_attrs.flatten {
                shape.flattened.push(ty);
                continue;
            }
            let raw_name = field
                .ident
                .as_ref()
                .map(ToString::to_string)
                .unwrap_or_default();
            let name = match field_attrs.rename {
                Some(renamed) => renamed,
                None => match input.rename_all {
                    Some(case) => case.apply(&raw_name),
                    None => raw_name.strip_prefix("r#").unwrap_or(&raw_name).to_string(),
                },
            };
            shape.fields.push(FieldDef {
                name,
                ty,
                optional: field_attrs.optional_on_none,
            });
        }
        Ok(shape)
    }
}

struct EnumBodyInput<'a> {
    tagging: &'a EnumTagging,
    rename_all: Option<CaseConvention>,
    rename_all_fields: Option<CaseConvention>,
    item: &'a ItemEnum,
}

impl TryFrom<EnumBodyInput<'_>> for TypeBody {
    type Error = TypegenError;

    fn try_from(input: EnumBodyInput<'_>) -> Result<Self, Self::Error> {
        let mut members = Vec::new();
        for variant in &input.item.variants {
            let attrs = VariantAttrs::try_from(variant.attrs.as_slice())?;
            if attrs.skip {
                continue;
            }
            let raw_name = variant.ident.to_string();
            let wire_name = match &attrs.rename {
                Some(renamed) => renamed.clone(),
                None => match input.rename_all {
                    Some(case) => case.apply(&raw_name),
                    None => raw_name,
                },
            };
            let member = TsType::try_from(VariantShapeInput {
                tagging: input.tagging,
                wire_name,
                field_case: attrs.rename_all.or(input.rename_all_fields),
                untagged: attrs.untagged,
                fields: &variant.fields,
            })?;
            if !members.contains(&member) {
                members.push(member);
            }
        }
        if members.is_empty() {
            return Ok(Self::Alias(TsType::Never));
        }
        Ok(Self::Union(members))
    }
}

struct UntaggedVariantInput<'a> {
    field_case: Option<CaseConvention>,
    fields: &'a Fields,
}

impl TryFrom<UntaggedVariantInput<'_>> for TsType {
    type Error = TypegenError;

    fn try_from(input: UntaggedVariantInput<'_>) -> Result<Self, Self::Error> {
        match TypeBody::try_from(StructBodyInput {
            rename_all: input.field_case,
            transparent: false,
            fields: input.fields,
        })? {
            TypeBody::Alias(ty) => Ok(ty),
            TypeBody::Interface(shape) => Ok(Self::Object(shape)),
            TypeBody::Union(members) => Ok(Self::Union(members)),
        }
    }
}

struct VariantShapeInput<'a> {
    tagging: &'a EnumTagging,
    wire_name: String,
    field_case: Option<CaseConvention>,
    untagged: bool,
    fields: &'a Fields,
}

impl TryFrom<VariantShapeInput<'_>> for TsType {
    type Error = TypegenError;

    fn try_from(input: VariantShapeInput<'_>) -> Result<Self, Self::Error> {
        if input.untagged || matches!(input.tagging, EnumTagging::Untagged) {
            return Self::try_from(UntaggedVariantInput {
                field_case: input.field_case,
                fields: input.fields,
            });
        }
        match input.tagging {
            EnumTagging::External => {
                if matches!(input.fields, Fields::Unit) {
                    return Ok(Self::Literal(input.wire_name));
                }
                let payload = Self::try_from(UntaggedVariantInput {
                    field_case: input.field_case,
                    fields: input.fields,
                })?;
                Ok(Self::Object(StructShape {
                    fields: vec![FieldDef {
                        name: input.wire_name,
                        ty: payload,
                        optional: false,
                    }],
                    flattened: Vec::new(),
                }))
            }
            EnumTagging::Internal { tag } => {
                let tag_field = FieldDef {
                    name: tag.clone(),
                    ty: Self::Literal(input.wire_name),
                    optional: false,
                };
                match input.fields {
                    Fields::Unit => Ok(Self::Object(StructShape {
                        fields: vec![tag_field],
                        flattened: Vec::new(),
                    })),
                    Fields::Named(named) => {
                        let mut shape = StructShape::try_from(NamedFieldsInput {
                            rename_all: input.field_case,
                            fields: named.named.iter().collect(),
                        })?;
                        shape.fields.insert(0, tag_field);
                        Ok(Self::Object(shape))
                    }
                    Fields::Unnamed(_) => {
                        let payload = Self::try_from(UntaggedVariantInput {
                            field_case: input.field_case,
                            fields: input.fields,
                        })?;
                        let tag_obj = Self::Object(StructShape {
                            fields: vec![tag_field],
                            flattened: Vec::new(),
                        });
                        Ok(Self::Intersection(vec![tag_obj, payload]))
                    }
                }
            }
            EnumTagging::Adjacent { tag, content } => {
                let mut shape_fields = vec![FieldDef {
                    name: tag.clone(),
                    ty: Self::Literal(input.wire_name),
                    optional: false,
                }];
                if !matches!(input.fields, Fields::Unit) {
                    let payload = Self::try_from(UntaggedVariantInput {
                        field_case: input.field_case,
                        fields: input.fields,
                    })?;
                    shape_fields.push(FieldDef {
                        name: content.clone(),
                        ty: payload,
                        optional: false,
                    });
                }
                Ok(Self::Object(StructShape {
                    fields: shape_fields,
                    flattened: Vec::new(),
                }))
            }
            EnumTagging::Untagged => Self::try_from(UntaggedVariantInput {
                field_case: input.field_case,
                fields: input.fields,
            }),
        }
    }
}
