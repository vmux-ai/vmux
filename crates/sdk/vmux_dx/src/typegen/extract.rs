use syn::visit::{self, Visit};
use syn::{Field, Fields, GenericParam, Generics, ItemEnum, ItemMod, ItemStruct, Variant};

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

    fn record_struct(&mut self, item: &ItemStruct) -> Result<(), TypegenError> {
        let attrs = ContainerAttrs::try_from(item.attrs.as_slice())?;
        if !attrs.should_extract() {
            return Ok(());
        }
        let name = item.ident.to_string();
        let type_params = GenericParamList::from(&item.generics).names;
        let builder = StructBuilder {
            rename_all: attrs.rename_all,
            transparent: attrs.transparent,
        };
        let body = builder.build(&item.fields)?;
        let is_unit = matches!(item.fields, Fields::Unit);
        self.schema.types.insert(
            name.clone(),
            ContractType {
                name: name.clone(),
                type_params,
                body,
            },
        );
        if let Some(event) = attrs.ui_event {
            let id = event
                .explicit_id
                .unwrap_or_else(|| CaseConvention::inferred_event_id(&name, event.version));
            self.schema.ui_events.insert(
                id.clone(),
                UiEventEntry {
                    id,
                    type_name: name.clone(),
                    is_unit,
                },
            );
        }
        if let Some(state) = attrs.ui_state {
            let id = state
                .explicit_id
                .unwrap_or_else(|| CaseConvention::inferred_event_id(&name, state.version));
            self.schema.ui_states.insert(
                id.clone(),
                UiStateEntry {
                    id,
                    type_name: name,
                    patch_type: state.patch_type,
                },
            );
        }
        Ok(())
    }

    fn record_enum(&mut self, item: &ItemEnum) -> Result<(), TypegenError> {
        let attrs = ContainerAttrs::try_from(item.attrs.as_slice())?;
        if !attrs.should_extract() {
            return Ok(());
        }
        let name = item.ident.to_string();
        let type_params = GenericParamList::from(&item.generics).names;
        let builder = EnumBuilder {
            tagging: attrs.tagging,
            rename_all: attrs.rename_all,
            rename_all_fields: attrs.rename_all_fields,
        };
        let body = builder.build(item)?;
        self.schema.types.insert(
            name.clone(),
            ContractType {
                name: name.clone(),
                type_params,
                body,
            },
        );
        if let Some(event) = attrs.ui_event {
            let id = event
                .explicit_id
                .unwrap_or_else(|| CaseConvention::inferred_event_id(&name, event.version));
            self.schema.ui_events.insert(
                id.clone(),
                UiEventEntry {
                    id,
                    type_name: name.clone(),
                    is_unit: false,
                },
            );
        }
        if let Some(variants_meta) = attrs.ui_event_variants {
            let expander = VariantRequestExpander {
                stem: name.strip_suffix("Operation").unwrap_or(&name).to_string(),
                meta: variants_meta,
            };
            expander.expand_into(item, &mut self.schema)?;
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
        if let Err(error) = self.record_struct(node) {
            self.error = Some(error);
        }
    }

    fn visit_item_enum(&mut self, node: &'ast ItemEnum) {
        if self.error.is_some() {
            return;
        }
        if let Err(error) = self.record_enum(node) {
            self.error = Some(error);
        }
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

struct VariantRequestExpander {
    stem: String,
    meta: VariantsMeta,
}

impl VariantRequestExpander {
    fn expand_into(
        &self,
        item: &ItemEnum,
        schema: &mut ContractSchema,
    ) -> Result<(), TypegenError> {
        let builder = StructBuilder {
            rename_all: None,
            transparent: false,
        };
        for variant in &item.variants {
            let request_name = format!("{}{}Request", self.stem, variant.ident);
            let mut fields: Vec<&Field> = self.meta.shared_fields.iter().collect();
            if let Fields::Named(named) = &variant.fields {
                fields.extend(named.named.iter());
            }
            let shape = builder.build_named_fields(fields.into_iter())?;
            let id = CaseConvention::inferred_event_id(&request_name, self.meta.version);
            schema.types.insert(
                request_name.clone(),
                ContractType {
                    name: request_name.clone(),
                    type_params: Vec::new(),
                    body: TypeBody::Interface(shape),
                },
            );
            schema.ui_events.insert(
                id.clone(),
                UiEventEntry {
                    id,
                    type_name: request_name,
                    is_unit: false,
                },
            );
        }
        Ok(())
    }
}

struct StructBuilder {
    rename_all: Option<CaseConvention>,
    transparent: bool,
}

impl StructBuilder {
    fn build(&self, fields: &Fields) -> Result<TypeBody, TypegenError> {
        match fields {
            Fields::Unit => Ok(TypeBody::Alias(TsType::Null)),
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
                    0 => Ok(TypeBody::Alias(TsType::Null)),
                    1 => Ok(TypeBody::Alias(types.remove(0))),
                    _ => Ok(TypeBody::Alias(TsType::Tuple(types))),
                }
            }
            Fields::Named(named) => {
                let shape = self.build_named_fields(named.named.iter())?;
                if self.transparent && shape.flattened.is_empty() && shape.fields.len() == 1 {
                    return Ok(TypeBody::Alias(shape.fields[0].ty.clone()));
                }
                Ok(TypeBody::Interface(shape))
            }
        }
    }

    fn build_named_fields<'a>(
        &self,
        fields: impl Iterator<Item = &'a Field>,
    ) -> Result<StructShape, TypegenError> {
        let mut shape = StructShape::default();
        for field in fields {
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
                None => match self.rename_all {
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

struct EnumBuilder {
    tagging: EnumTagging,
    rename_all: Option<CaseConvention>,
    rename_all_fields: Option<CaseConvention>,
}

impl EnumBuilder {
    fn build(&self, item: &ItemEnum) -> Result<TypeBody, TypegenError> {
        let mut members = Vec::new();
        for variant in &item.variants {
            let attrs = VariantAttrs::try_from(variant.attrs.as_slice())?;
            if attrs.skip {
                continue;
            }
            let member = self.build_variant(variant, &attrs)?;
            if !members.contains(&member) {
                members.push(member);
            }
        }
        if members.is_empty() {
            return Ok(TypeBody::Alias(TsType::Never));
        }
        Ok(TypeBody::Union(members))
    }

    fn build_variant(
        &self,
        variant: &Variant,
        attrs: &VariantAttrs,
    ) -> Result<TsType, TypegenError> {
        let raw_name = variant.ident.to_string();
        let wire_name = match &attrs.rename {
            Some(renamed) => renamed.clone(),
            None => match self.rename_all {
                Some(case) => case.apply(&raw_name),
                None => raw_name,
            },
        };
        let shape_builder = VariantShapeBuilder {
            wire_name,
            field_case: attrs.rename_all.or(self.rename_all_fields),
        };
        if attrs.untagged {
            return shape_builder.untagged(&variant.fields);
        }
        match &self.tagging {
            EnumTagging::External => shape_builder.external(&variant.fields),
            EnumTagging::Internal { tag } => shape_builder.internal(tag, &variant.fields),
            EnumTagging::Adjacent { tag, content } => {
                shape_builder.adjacent(tag, content, &variant.fields)
            }
            EnumTagging::Untagged => shape_builder.untagged(&variant.fields),
        }
    }
}

struct VariantShapeBuilder {
    wire_name: String,
    field_case: Option<CaseConvention>,
}

impl VariantShapeBuilder {
    fn external(&self, fields: &Fields) -> Result<TsType, TypegenError> {
        if matches!(fields, Fields::Unit) {
            return Ok(TsType::Literal(self.wire_name.clone()));
        }
        let payload = self.untagged(fields)?;
        Ok(TsType::Object(StructShape {
            fields: vec![FieldDef {
                name: self.wire_name.clone(),
                ty: payload,
                optional: false,
            }],
            flattened: Vec::new(),
        }))
    }

    fn internal(&self, tag_key: &str, fields: &Fields) -> Result<TsType, TypegenError> {
        let tag_field = FieldDef {
            name: tag_key.to_string(),
            ty: TsType::Literal(self.wire_name.clone()),
            optional: false,
        };
        match fields {
            Fields::Unit => Ok(TsType::Object(StructShape {
                fields: vec![tag_field],
                flattened: Vec::new(),
            })),
            Fields::Named(named) => {
                let mut shape = StructBuilder {
                    rename_all: self.field_case,
                    transparent: false,
                }
                .build_named_fields(named.named.iter())?;
                shape.fields.insert(0, tag_field);
                Ok(TsType::Object(shape))
            }
            Fields::Unnamed(_) => {
                let payload = self.untagged(fields)?;
                let tag_obj = TsType::Object(StructShape {
                    fields: vec![tag_field],
                    flattened: Vec::new(),
                });
                Ok(TsType::Intersection(vec![tag_obj, payload]))
            }
        }
    }

    fn adjacent(
        &self,
        tag_key: &str,
        content_key: &str,
        fields: &Fields,
    ) -> Result<TsType, TypegenError> {
        let mut shape_fields = vec![FieldDef {
            name: tag_key.to_string(),
            ty: TsType::Literal(self.wire_name.clone()),
            optional: false,
        }];
        if !matches!(fields, Fields::Unit) {
            let payload = self.untagged(fields)?;
            shape_fields.push(FieldDef {
                name: content_key.to_string(),
                ty: payload,
                optional: false,
            });
        }
        Ok(TsType::Object(StructShape {
            fields: shape_fields,
            flattened: Vec::new(),
        }))
    }

    fn untagged(&self, fields: &Fields) -> Result<TsType, TypegenError> {
        let builder = StructBuilder {
            rename_all: self.field_case,
            transparent: false,
        };
        match builder.build(fields)? {
            TypeBody::Alias(ty) => Ok(ty),
            TypeBody::Interface(shape) => Ok(TsType::Object(shape)),
            TypeBody::Union(members) => Ok(TsType::Union(members)),
        }
    }
}
