//! WebAssembly exports for JavaScript hosts, published as `@effect-lang/core`: the compiler for
//! bundlers, runtimes and the command line, the formatter, the content mapper, and the
//! formatting language server for editors.
//!
//! The functions return objects whose TypeScript types are declared below, so that hosts do not
//! declare them again. Paths are absolute, with `/` or `\` separators. The module reads the
//! configuration and `package.json` files it needs itself, through Node's `fs`, which Deno and
//! Bun provide as well.

use std::cell::RefCell;

use effect_lang_compiler::Diagnostic as SourceDiagnostic;
use effect_lang_compiler::format::FormatError;
use effect_lang_compiler::{diagnostics::line_column, project};
use serde_json::json;
use wasm_bindgen::prelude::*;

thread_local! {
    static SERVER: RefCell<effect_lang_mapper::Server> = RefCell::new(effect_lang_mapper::Server::new());
    static FORMAT_SERVER: RefCell<effect_lang_mapper::format_server::FormatServer> =
        RefCell::new(effect_lang_mapper::format_server::FormatServer::new());
}

#[wasm_bindgen(typescript_custom_section)]
const TYPES: &str = r#"
/** A problem the compiler found in a file. */
export interface Diagnostic {
  readonly message: string;
  /** `1001` to `1006`; the language reference lists them. */
  readonly code: number;
  /** UTF-8 byte offsets of the span. */
  readonly start: number;
  readonly end: number;
  /** 1-based. */
  readonly line: number;
  /** 0-based, in UTF-16 code units. */
  readonly column: number;
  /** `file:line:column: effectN: message`, the form every tool prints. */
  readonly text: string;
}

/** A span of the generated code and the source span it came from, for `effect-lang emit --map`. */
export interface Span {
  readonly kind: string;
  /** UTF-8 byte offset and length in the generated code. */
  readonly generated: readonly [number, number];
  /** UTF-8 byte offset and length in the source. */
  readonly source: readonly [number, number];
  /** The source text of the span. */
  readonly text: string;
}

export interface Compiled {
  /** The generated TypeScript. */
  readonly code: string;
  /** A version 3 source map from `code` to the source, as JSON. */
  readonly map: string;
  readonly diagnostics: ReadonlyArray<Diagnostic>;
  /** Only when asked for. */
  readonly spans?: ReadonlyArray<Span>;
}

export interface Formatted {
  /** The formatted source; missing when the file has a syntax error or `bug` is set. */
  readonly code?: string;
  readonly diagnostics?: ReadonlyArray<Diagnostic>;
  /**
   * Set when the result would have changed the code, not only its layout, which is a bug in the
   * formatter: `file:line:column: message`, ready to show. The file must stay as it is.
   */
  readonly bug?: string;
  /** A message for each configuration file that could not be read. */
  readonly problems: ReadonlyArray<string>;
}
"#;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = JSON, js_name = parse)]
    fn json_parse(text: &str) -> JsValue;
}

#[wasm_bindgen(module = "fs")]
extern "C" {
    #[wasm_bindgen(js_name = readFileSync, catch)]
    fn read_file_sync(path: &str, encoding: &str) -> Result<JsValue, JsValue>;
}

/// The text of the file at `path`, or `None` when it cannot be read.
fn read(path: &str) -> Option<String> {
    read_file_sync(path, "utf8").ok()?.as_string()
}

/// Compiles `source` as the file at `path`. Service keys start from the nearest `package.json`.
/// With `spans`, the result also lists the span map.
#[wasm_bindgen(unchecked_return_type = "Compiled")]
pub fn compile(source: &str, path: &str, spans: Option<bool>) -> JsValue {
    let options = effect_lang_compiler::Options {
        key_base: project::key_base(path, &mut read),
    };
    let out = effect_lang_compiler::compile(source, &options);
    let map = effect_lang_compiler::source_map(source, &out, &format!("{path}.ts"), path);
    let mut result = json!({
        "code": out.code,
        "map": map,
        "diagnostics": diagnostics(path, source, &out.diagnostics),
    });
    if spans == Some(true) {
        result["spans"] = out
            .mappings
            .iter()
            .map(|m| {
                let (start, len) = (m.original_start as usize, m.original_len as usize);
                json!({
                    "kind": format!("{:?}", m.kind),
                    "generated": [m.virtual_start, m.virtual_len],
                    "source": [m.original_start, m.original_len],
                    "text": source.get(start..start + len).unwrap_or(""),
                })
            })
            .collect();
    }
    json_parse(&result.to_string())
}

/// Formats `source` as the file at `path`, with the options of the nearest Prettier or Oxfmt
/// configuration.
#[wasm_bindgen(unchecked_return_type = "Formatted")]
pub fn format(source: &str, path: &str) -> JsValue {
    let (options, problems) =
        effect_lang_compiler::format::config::options_for_file(path, &mut read);
    let result = match effect_lang_compiler::format::format(source, &options) {
        Ok(code) => json!({ "code": code, "problems": problems }),
        Err(FormatError::Syntax(diags)) => {
            json!({ "diagnostics": diagnostics(path, source, &diags), "problems": problems })
        }
        Err(FormatError::Bug(bug)) => json!({ "bug": bug.render(path), "problems": problems }),
    };
    json_parse(&result.to_string())
}

/// Handles one content mapper JSON-RPC message. Returns the response, or an empty string for a
/// notification.
#[wasm_bindgen]
pub fn handle(message: &str) -> String {
    SERVER.with(|s| {
        s.borrow_mut()
            .handle(message, &mut read)
            .unwrap_or_default()
    })
}

/// Handles one message of the formatting language server. Returns the response, or an empty
/// string for a notification.
#[wasm_bindgen(js_name = handleFormat)]
pub fn handle_format(message: &str) -> String {
    FORMAT_SERVER.with(|s| {
        s.borrow_mut()
            .handle(message, &mut read)
            .unwrap_or_default()
    })
}

fn diagnostics(path: &str, source: &str, diags: &[SourceDiagnostic]) -> Vec<serde_json::Value> {
    diags
        .iter()
        .map(|d| {
            let (line, column) = line_column(source, d.start);
            json!({
                "message": d.message,
                "code": d.code,
                "start": d.start,
                "end": d.end,
                "line": line,
                "column": column,
                "text": d.render(path, source),
            })
        })
        .collect()
}
