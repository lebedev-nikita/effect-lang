//! The Effect Lang compiler: turns `.effect` source into TypeScript that uses Effect 4, with a span map
//! back to the source for TypeScript's content mapper protocol and a source map for bundlers.
//!
//! The compiler is purely syntactic. It knows no types; `tsc` checks the generated code.

pub mod ast;
pub mod code;
pub mod diagnostics;
pub mod format;
pub mod lower;
pub mod parser;
pub mod scanner;

pub use code::{Kind, Mapping};
pub use diagnostics::Diagnostic;

#[derive(Debug, Clone, Default)]
pub struct Options {
    /// Prefix of service keys and schema identifiers, usually the module path without its
    /// extension, relative to the project root.
    pub key_base: String,
}

#[derive(Debug, Clone)]
pub struct Output {
    pub code: String,
    pub mappings: Vec<Mapping>,
    pub diagnostics: Vec<Diagnostic>,
}

pub fn compile(src: &str, options: &Options) -> Output {
    let (module, mut diagnostics) = parser::parse_module(src);
    let (code, mut lower_diags) = lower::lower_module(
        src,
        &module,
        &lower::Options {
            key_base: options.key_base.clone(),
        },
    );
    diagnostics.append(&mut lower_diags);
    diagnostics.sort_by_key(|d| (d.start, d.end));
    diagnostics.dedup();
    let (code, mappings) = code.render(src);
    Output {
        code,
        mappings,
        diagnostics,
    }
}

/// A version 3 source map for `output`, with `source` as the name of the original file.
pub fn source_map(src: &str, output: &Output, file: &str, source: &str) -> String {
    code::source_map(src, &output.code, &output.mappings, file, source)
}
