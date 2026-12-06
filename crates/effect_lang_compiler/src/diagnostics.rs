//! Problems found in the source, in source coordinates.

/// A problem in the source. Offsets are UTF-8 byte offsets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Diagnostic {
    pub message: String,
    pub start: u32,
    pub end: u32,
    pub code: u32,
}

/// The source does not follow the grammar.
pub const SYNTAX: u32 = 1001;
/// A construct is used where the language does not allow it.
pub const MISPLACED: u32 = 1002;
/// A name is reserved by the language.
pub const RESERVED: u32 = 1003;
/// A construct is valid TypeScript but not part of the language.
pub const REMOVED: u32 = 1004;
/// A declaration cannot be compiled to a schema.
pub const SCHEMA: u32 = 1005;
/// A value is computed and thrown away.
pub const UNUSED: u32 = 1006;

impl Diagnostic {
    pub fn new(code: u32, message: impl Into<String>, start: u32, end: u32) -> Self {
        Diagnostic {
            message: message.into(),
            start,
            end: end.max(start),
            code,
        }
    }
}

pub type PResult<T> = Result<T, Diagnostic>;
