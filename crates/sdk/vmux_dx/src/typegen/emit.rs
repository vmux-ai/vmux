use std::fmt::{self, Write};

use crate::typegen::schema::{
    ContractSchema, ContractType, SourceBatch, StructShape, TypeBody, TypegenError,
};
use crate::typegen::ty::TsType;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TypeScriptModule {
    pub content: String,
}

impl From<&ContractSchema> for TypeScriptModule {
    fn from(schema: &ContractSchema) -> Self {
        let mut writer = ModuleWriter::default();
        for (index, item) in schema.types.values().enumerate() {
            if index > 0 {
                writer.out.push('\n');
            }
            writer.write_contract_type(item);
        }
        if !schema.ui_events.is_empty() {
            if !writer.out.is_empty() {
                writer.out.push('\n');
            }
            writer.out.push_str("export interface VmuxUiEventMap {\n");
            for entry in schema.ui_events.values() {
                let _ = writeln!(
                    writer.out,
                    "  {}: {};",
                    QuotedLiteral(&entry.id),
                    entry.type_name
                );
            }
            writer.out.push_str("}\n");
        }
        if !schema.ui_states.is_empty() {
            if !writer.out.is_empty() {
                writer.out.push('\n');
            }
            writer.out.push_str("export interface VmuxUiStateMap {\n");
            for entry in schema.ui_states.values() {
                let _ = writeln!(
                    writer.out,
                    "  {}: {};",
                    QuotedLiteral(&entry.id),
                    entry.type_name
                );
            }
            writer.out.push_str("}\n");
        }
        Self {
            content: writer.out,
        }
    }
}

impl From<ContractSchema> for TypeScriptModule {
    fn from(schema: ContractSchema) -> Self {
        Self::from(&schema)
    }
}

impl TryFrom<&str> for TypeScriptModule {
    type Error = TypegenError;

    fn try_from(source: &str) -> Result<Self, Self::Error> {
        let schema = ContractSchema::try_from(source)?;
        Ok(Self::from(&schema))
    }
}

impl TryFrom<SourceBatch> for TypeScriptModule {
    type Error = TypegenError;

    fn try_from(batch: SourceBatch) -> Result<Self, Self::Error> {
        let schema = ContractSchema::try_from(batch)?;
        Ok(Self::from(&schema))
    }
}

impl From<TypeScriptModule> for String {
    fn from(module: TypeScriptModule) -> Self {
        module.content
    }
}

impl AsRef<str> for TypeScriptModule {
    fn as_ref(&self) -> &str {
        &self.content
    }
}

impl fmt::Display for TypeScriptModule {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.content)
    }
}

#[derive(Default)]
struct ModuleWriter {
    out: String,
}

impl ModuleWriter {
    fn write_contract_type(&mut self, item: &ContractType) {
        let mut generics = String::new();
        if !item.type_params.is_empty() {
            generics.push('<');
            generics.push_str(&item.type_params.join(", "));
            generics.push('>');
        }
        match &item.body {
            TypeBody::Interface(shape) if shape.flattened.is_empty() => {
                let _ = write!(self.out, "export interface {}{}", item.name, generics);
                self.write_block_fields(shape);
                self.out.push('\n');
            }
            TypeBody::Interface(shape) => {
                let _ = write!(self.out, "export type {}{} = ", item.name, generics);
                let mut parts = Vec::new();
                if !shape.fields.is_empty() {
                    parts.push(InlineObject(shape).to_string());
                }
                for flat in &shape.flattened {
                    parts.push(AtomicType(flat).to_string());
                }
                self.out.push_str(&parts.join(" & "));
                self.out.push_str(";\n");
            }
            TypeBody::Alias(ty) => {
                let _ = writeln!(
                    self.out,
                    "export type {}{} = {};",
                    item.name,
                    generics,
                    FormattedType(ty)
                );
            }
            TypeBody::Union(members) => {
                let _ = write!(self.out, "export type {}{}", item.name, generics);
                let multiline = members.len() > 1
                    && members
                        .iter()
                        .any(|ty| matches!(ty, TsType::Object(_) | TsType::Intersection(_)));
                if multiline {
                    self.out.push_str(" =\n");
                    for (index, member) in members.iter().enumerate() {
                        let suffix = if index + 1 == members.len() { ";" } else { "" };
                        let _ = writeln!(self.out, "  | {}{suffix}", FormattedType(member));
                    }
                } else {
                    self.out.push_str(" = ");
                    for (index, member) in members.iter().enumerate() {
                        if index > 0 {
                            self.out.push_str(" | ");
                        }
                        let _ = write!(self.out, "{}", FormattedType(member));
                    }
                    self.out.push_str(";\n");
                }
            }
        }
    }

    fn write_block_fields(&mut self, shape: &StructShape) {
        if shape.fields.is_empty() {
            self.out.push_str(" {}");
            return;
        }
        self.out.push_str(" {\n");
        for field in &shape.fields {
            let opt = if field.optional { "?" } else { "" };
            let _ = writeln!(
                self.out,
                "  {}{}: {};",
                PropertyKey(&field.name),
                opt,
                FormattedType(&field.ty)
            );
        }
        self.out.push('}');
    }
}

struct FormattedType<'a>(&'a TsType);

impl fmt::Display for FormattedType<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            TsType::Boolean => f.write_str("boolean"),
            TsType::Number => f.write_str("number"),
            TsType::String => f.write_str("string"),
            TsType::Null => f.write_str("null"),
            TsType::Unknown => f.write_str("unknown"),
            TsType::Never => f.write_str("never"),
            TsType::Literal(value) => write!(f, "{}", QuotedLiteral(value)),
            TsType::Array(inner) => write!(f, "{}[]", AtomicType(inner)),
            TsType::Tuple(items) => {
                f.write_str("[")?;
                for (index, item) in items.iter().enumerate() {
                    if index > 0 {
                        f.write_str(", ")?;
                    }
                    write!(f, "{}", FormattedType(item))?;
                }
                f.write_str("]")
            }
            TsType::Record(key, value) => {
                write!(
                    f,
                    "Record<{}, {}>",
                    FormattedType(key),
                    FormattedType(value)
                )
            }
            TsType::Named { name, args } => {
                f.write_str(name)?;
                if !args.is_empty() {
                    f.write_str("<")?;
                    for (index, arg) in args.iter().enumerate() {
                        if index > 0 {
                            f.write_str(", ")?;
                        }
                        write!(f, "{}", FormattedType(arg))?;
                    }
                    f.write_str(">")?;
                }
                Ok(())
            }
            TsType::Object(shape) => {
                if shape.flattened.is_empty() {
                    return write!(f, "{}", InlineObject(shape));
                }
                let mut first = true;
                if !shape.fields.is_empty() {
                    write!(f, "{}", InlineObject(shape))?;
                    first = false;
                }
                for flat in &shape.flattened {
                    if !first {
                        f.write_str(" & ")?;
                    }
                    write!(f, "{}", AtomicType(flat))?;
                    first = false;
                }
                Ok(())
            }
            TsType::Union(members) => {
                for (index, member) in members.iter().enumerate() {
                    if index > 0 {
                        f.write_str(" | ")?;
                    }
                    write!(f, "{}", FormattedType(member))?;
                }
                Ok(())
            }
            TsType::Intersection(members) => {
                for (index, member) in members.iter().enumerate() {
                    if index > 0 {
                        f.write_str(" & ")?;
                    }
                    write!(f, "{}", AtomicType(member))?;
                }
                Ok(())
            }
        }
    }
}

struct AtomicType<'a>(&'a TsType);

impl fmt::Display for AtomicType<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let needs_parens = matches!(self.0, TsType::Union(_) | TsType::Intersection(_));
        if needs_parens {
            write!(f, "({})", FormattedType(self.0))
        } else {
            write!(f, "{}", FormattedType(self.0))
        }
    }
}

struct InlineObject<'a>(&'a StructShape);

impl fmt::Display for InlineObject<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.fields.is_empty() {
            return f.write_str("Record<string, never>");
        }
        f.write_str("{ ")?;
        for (index, field) in self.0.fields.iter().enumerate() {
            if index > 0 {
                f.write_str("; ")?;
            }
            let opt = if field.optional { "?" } else { "" };
            write!(
                f,
                "{}{}: {}",
                PropertyKey(&field.name),
                opt,
                FormattedType(&field.ty)
            )?;
        }
        f.write_str(" }")
    }
}

struct PropertyKey<'a>(&'a str);

impl fmt::Display for PropertyKey<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut chars = self.0.chars();
        let valid_ident = match chars.next() {
            Some(first) if first.is_ascii_alphabetic() || first == '_' || first == '$' => {
                chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_' || ch == '$')
            }
            _ => false,
        };
        if valid_ident {
            f.write_str(self.0)
        } else {
            write!(f, "{}", QuotedLiteral(self.0))
        }
    }
}

struct QuotedLiteral<'a>(&'a str);

impl fmt::Display for QuotedLiteral<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("\"")?;
        for ch in self.0.chars() {
            match ch {
                '\\' => f.write_str("\\\\")?,
                '"' => f.write_str("\\\"")?,
                '\n' => f.write_str("\\n")?,
                '\r' => f.write_str("\\r")?,
                '\t' => f.write_str("\\t")?,
                other => f.write_char(other)?,
            }
        }
        f.write_str("\"")
    }
}
