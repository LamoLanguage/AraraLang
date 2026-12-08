use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Type {
    Int,
    Bool,
    Unit,
    Never,
    Error,
}

impl Type {
    pub fn is_compatible_with(self, expected: Self) -> bool {
        self == expected
            || self == Self::Never
            || self == Self::Error
            || expected == Self::Error
    }

    pub fn unify(self, other: Self) -> Option<Self> {
        if self == Self::Error || other == Self::Error {
            Some(Self::Error)
        } else if self == Self::Never {
            Some(other)
        } else if other == Self::Never || self == other {
            Some(self)
        } else {
            None
        }
    }
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int => write!(f, "int"),
            Self::Bool => write!(f, "bool"),
            Self::Unit => write!(f, "()"),
            Self::Never => write!(f, "!"),
            Self::Error => write!(f, "<error>"),
        }
    }
}
