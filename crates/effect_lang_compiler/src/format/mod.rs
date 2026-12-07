//! The formatter: prints `.effect` source in the style of Prettier.
//!
//! The source is parsed, printed into a document of groups and possible line breaks
//! ([`doc`]), and the document is fitted into the line width. Comments are attached to the
//! nearest list item; a statement with a comment the printer cannot place keeps its text. The
//! result is checked against the source before it is returned ([`verify`]).

pub mod config;
pub(crate) mod doc;
mod print;
mod tokens;
mod verify;

use crate::diagnostics::{Diagnostic, RESERVED, line_column};
use crate::parser::parse_module;
use crate::scanner::tokenize_with_comments;

/// Where to report a bug in the formatter.
pub const ISSUES: &str = "https://github.com/lebedev-nikita/effect-lang/issues";

/// Where trailing commas go when a list breaks over several lines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrailingComma {
    /// After every list: arguments, parameters, arrays, objects, `match` arms.
    All,
    /// Only in arrays, objects and `match` arms.
    Es5,
    None,
}

/// The options, named as in Prettier and Oxfmt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormatOptions {
    pub print_width: usize,
    pub tab_width: usize,
    pub use_tabs: bool,
    /// End statements with `;`. The language does not need them.
    pub semi: bool,
    pub single_quote: bool,
    pub trailing_comma: TrailingComma,
}

impl Default for FormatOptions {
    fn default() -> Self {
        FormatOptions {
            print_width: 100,
            tab_width: 2,
            use_tabs: false,
            semi: false,
            single_quote: false,
            trailing_comma: TrailingComma::All,
        }
    }
}

/// Why a file was not formatted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FormatError {
    /// The file has syntax errors.
    Syntax(Vec<Diagnostic>),
    /// The formatted text would not be the program it came from.
    Bug(Bug),
}

/// The formatter would have changed the code, not only its layout: always a bug in the formatter.
/// The position is that of the first difference in the source.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bug {
    /// 1-based.
    pub line: u32,
    /// 1-based, in UTF-16 code units.
    pub column: u32,
    /// What differs there.
    pub detail: String,
}

impl Bug {
    /// `file:line:column: message`, the form diagnostics are printed in.
    pub fn render(&self, file: &str) -> String {
        format!(
            "{file}:{}:{}: not formatted, because the result would change the code: {}. This is a \
             bug in the formatter; please report it with this file at {ISSUES}",
            self.line, self.column, self.detail
        )
    }
}

/// Formats a source file. A file with syntax errors is not formatted, and neither is one whose
/// result would differ from the source in more than layout, quotes and separators.
pub fn format(src: &str, options: &FormatOptions) -> Result<String, FormatError> {
    let normalized;
    let src = if src.contains('\r') {
        normalized = src.replace("\r\n", "\n");
        normalized.as_str()
    } else {
        src
    };
    let (module, diagnostics) = parse_module(src);
    // Reserved names are reported by the parser without losing any code; anything else means
    // that part of the file was skipped.
    let errors: Vec<Diagnostic> = diagnostics
        .into_iter()
        .filter(|d| d.code != RESERVED)
        .collect();
    if !errors.is_empty() {
        return Err(FormatError::Syntax(errors));
    }
    let (tokens, comments) =
        tokenize_with_comments(src).map_err(|d| FormatError::Syntax(vec![d]))?;
    if module.stmts.is_empty() && comments.is_empty() {
        return Ok(String::new());
    }
    let mut printer = print::Printer::new(src, options, tokens.clone(), comments.clone());
    let mut d = printer.module(&module);
    doc::propagate_breaks(&mut d);
    let out = doc::print(
        &d,
        &doc::Layout {
            width: options.print_width,
            use_tabs: options.use_tabs,
            tab_width: options.tab_width,
        },
    );
    verify::check(src, &tokens, &comments, &module, &out).map_err(|d| {
        let (line, column) = line_column(src, d.offset);
        FormatError::Bug(Bug {
            line,
            column: column + 1,
            detail: d.detail,
        })
    })?;
    Ok(out)
}
