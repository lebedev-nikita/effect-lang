//! The formatter: prints `.effect` source in the style of Prettier.
//!
//! The source is parsed, printed into a document of groups and possible line breaks
//! ([`doc`]), and the document is fitted into the line width. Comments are attached to the
//! nearest list item; a statement with a comment the printer cannot place keeps its text.

pub mod config;
pub(crate) mod doc;
mod print;
mod tokens;

use crate::diagnostics::{Diagnostic, RESERVED};
use crate::parser::parse_module;
use crate::scanner::tokenize_with_comments;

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

/// Formats a source file. A file with syntax errors is not formatted; the errors are returned.
pub fn format(src: &str, options: &FormatOptions) -> Result<String, Vec<Diagnostic>> {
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
        return Err(errors);
    }
    let (tokens, comments) = tokenize_with_comments(src).map_err(|d| vec![d])?;
    if module.stmts.is_empty() && comments.is_empty() {
        return Ok(String::new());
    }
    let mut printer = print::Printer::new(src, options, tokens, comments);
    let mut d = printer.module(&module);
    doc::propagate_breaks(&mut d);
    Ok(doc::print(
        &d,
        &doc::Layout {
            width: options.print_width,
            use_tabs: options.use_tabs,
            tab_width: options.tab_width,
        },
    ))
}
