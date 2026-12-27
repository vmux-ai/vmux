use syn::{GenericArgument, PathArguments, PathSegment, Type, TypePath};

use crate::typegen::schema::StructShape;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TsType {
    Boolean,
    Number,
    String,
    Null,
    Unknown,
    Never,
    Literal(String),
    Array(Box<TsType>),
    Tuple(Vec<TsType>),
    Record(Box<TsType>, Box<TsType>),
    Named { name: String, args: Vec<TsType> },
    Object(StructShape),
    Union(Vec<TsType>),
    Intersection(Vec<TsType>),
}

impl From<&Type> for TsType {
    fn from(ty: &Type) -> Self {
        match ty {
            Type::Path(type_path) => Self::from_type_path(type_path),
            Type::Reference(reference) => Self::from(reference.elem.as_ref()),
            Type::Slice(slice) => Self::Array(Box::new(Self::from(slice.elem.as_ref()))),
            Type::Array(array) => Self::Array(Box::new(Self::from(array.elem.as_ref()))),
            Type::Tuple(tuple) => {
                if tuple.elems.is_empty() {
                    Self::Null
                } else {
                    Self::Tuple(tuple.elems.iter().map(Self::from).collect())
                }
            }
            Type::Group(group) => Self::from(group.elem.as_ref()),
            Type::Paren(paren) => Self::from(paren.elem.as_ref()),
            Type::Never(_) => Self::Never,
            _ => Self::Unknown,
        }
    }
}

impl TsType {
    fn from_type_path(type_path: &TypePath) -> Self {
        let Some(segment) = type_path.path.segments.last() else {
            return Self::Unknown;
        };
        let name = segment.ident.to_string();
        let args = Self::segment_type_args(segment);
        match name.as_str() {
            "bool" => Self::Boolean,
            "i8" | "i16" | "i32" | "i64" | "i128" | "isize" | "u8" | "u16" | "u32" | "u64"
            | "u128" | "usize" | "f32" | "f64" | "NonZeroI8" | "NonZeroI16" | "NonZeroI32"
            | "NonZeroI64" | "NonZeroI128" | "NonZeroIsize" | "NonZeroU8" | "NonZeroU16"
            | "NonZeroU32" | "NonZeroU64" | "NonZeroU128" | "NonZeroUsize" => Self::Number,
            "String" | "str" | "char" | "Path" | "PathBuf" | "OsStr" | "OsString" | "Uuid"
            | "Url" => Self::String,
            "Value" => Self::Unknown,
            "Option" => Self::nullable(args.into_iter().next().unwrap_or(Self::Unknown)),
            "Vec" | "VecDeque" | "HashSet" | "BTreeSet" | "IndexSet" => {
                Self::Array(Box::new(args.into_iter().next().unwrap_or(Self::Unknown)))
            }
            "SmallVec" => match args.into_iter().next() {
                Some(Self::Array(inner)) => Self::Array(inner),
                Some(other) => Self::Array(Box::new(other)),
                None => Self::Array(Box::new(Self::Unknown)),
            },
            "HashMap" | "BTreeMap" | "IndexMap" => {
                let mut iter = args.into_iter();
                let key = iter.next().unwrap_or(Self::String);
                let value = iter.next().unwrap_or(Self::Unknown);
                Self::Record(Box::new(key), Box::new(value))
            }
            "Box" | "Arc" | "Rc" | "Cow" => args.into_iter().next().unwrap_or(Self::Unknown),
            _ => Self::Named { name, args },
        }
    }

    fn segment_type_args(segment: &PathSegment) -> Vec<Self> {
        let PathArguments::AngleBracketed(arguments) = &segment.arguments else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for arg in &arguments.args {
            if let GenericArgument::Type(ty) = arg {
                out.push(Self::from(ty));
            }
        }
        out
    }

    fn nullable(inner: Self) -> Self {
        match inner {
            Self::Null => Self::Null,
            Self::Union(mut members) => {
                if !members.contains(&Self::Null) {
                    members.push(Self::Null);
                }
                Self::Union(members)
            }
            other => Self::Union(vec![other, Self::Null]),
        }
    }
}
