use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct StructId(pub u32);

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Type {
    Int,
    Bool,
    Str,
    List(Box<Type>),
    Struct(StructId),
    Unit,
    Never,
    Error,
}

impl Type {
    pub fn is_rc(&self) -> bool {
        matches!(self, Self::Str | Self::List(_) | Self::Struct(_))
    }

    pub fn is_compatible_with(&self, expected: &Self) -> bool {
        self == expected
            || *self == Self::Never
            || *self == Self::Error
            || *expected == Self::Error
    }

    pub fn unify(&self, other: &Self) -> Option<Self> {
        if *self == Self::Error || *other == Self::Error {
            Some(Self::Error)
        } else if *self == Self::Never {
            Some(other.clone())
        } else if *other == Self::Never || self == other {
            Some(self.clone())
        } else {
            None
        }
    }

    pub fn display_with(&self, struct_names: &[String]) -> String {
        match self {
            Self::Int => "int".to_string(),
            Self::Bool => "bool".to_string(),
            Self::Str => "str".to_string(),
            Self::List(elem) => format!("[{}]", elem.display_with(struct_names)),
            Self::Struct(id) => struct_names
                .get(id.0 as usize)
                .cloned()
                .unwrap_or_else(|| format!("struct#{}", id.0)),
            Self::Unit => "()".to_string(),
            Self::Never => "!".to_string(),
            Self::Error => "<error>".to_string(),
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int => write!(f, "int"),
            Self::Bool => write!(f, "bool"),
            Self::Str => write!(f, "str"),
            Self::List(elem) => write!(f, "[{elem}]"),
            Self::Struct(id) => write!(f, "struct#{}", id.0),
            Self::Unit => write!(f, "()"),
            Self::Never => write!(f, "!"),
            Self::Error => write!(f, "<error>"),
        }
    }
}
