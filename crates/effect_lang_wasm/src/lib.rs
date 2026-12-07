//! WebAssembly exports for JavaScript hosts: the content mapper, the bundler plugin, and the
//! formatter for editors.

use std::cell::RefCell;

use serde_json::json;
use wasm_bindgen::prelude::*;

thread_local! {
    static SERVER: RefCell<effect_lang_mapper::Server> = RefCell::new(effect_lang_mapper::Server::new());
    static FORMAT_SERVER: RefCell<effect_lang_mapper::format_server::FormatServer> =
        RefCell::new(effect_lang_mapper::format_server::FormatServer::new());
}

#[wasm_bindgen]
extern "C" {
    /// Returns the text of a file, or `undefined` when there is none.
    #[wasm_bindgen(typescript_type = "(path: string) => string | undefined")]
    pub type ReadFile;

    #[wasm_bindgen(method, js_name = call)]
    fn call(this: &ReadFile, this_arg: &JsValue, path: &str) -> Option<String>;
}

/// Formats a file with the options of the nearest Prettier or Oxfmt configuration, which
/// `read_file` reads. Returns JSON: `{ code, problems }`, or `{ diagnostics, problems }` when the
/// file has a syntax error, as in `compile`. `problems` has a message for each configuration file
/// that could not be read. `path` is absolute.
#[wasm_bindgen]
pub fn format(source: &str, path: &str, read_file: &ReadFile) -> String {
    let mut read = |p: &str| read_file.call(&JsValue::NULL, p);
    let (options, problems) =
        effect_lang_compiler::format::config::options_for_file(path, &mut read);
    match effect_lang_compiler::format::format(source, &options) {
        Ok(code) => json!({ "code": code, "problems": problems }).to_string(),
        Err(diags) => {
            json!({ "diagnostics": diagnostics(source, &diags), "problems": problems }).to_string()
        }
    }
}

/// Handles one message of the formatting language server. Returns the response, or an empty
/// string for a notification.
#[wasm_bindgen(js_name = handleFormat)]
pub fn handle_format(message: &str, read_file: &ReadFile) -> String {
    let mut read = |p: &str| read_file.call(&JsValue::NULL, p);
    FORMAT_SERVER.with(|s| {
        s.borrow_mut()
            .handle(message, &mut read)
            .unwrap_or_default()
    })
}

/// Handles one content mapper JSON-RPC message. Returns the response, or an empty string for a
/// notification.
#[wasm_bindgen]
pub fn handle(message: &str) -> String {
    SERVER.with(|s| s.borrow_mut().handle(message).unwrap_or_default())
}

/// Compiles a Effect Lang file for a bundler. Returns JSON:
/// `{ code, map, diagnostics: [{ message, code, start, end, line, column }] }`, where `line` is
/// 1-based and `column` 0-based.
#[wasm_bindgen]
pub fn compile(source: &str, file_name: &str, key_base: &str) -> String {
    let out = effect_lang_compiler::compile(
        source,
        &effect_lang_compiler::Options {
            key_base: key_base.to_string(),
        },
    );
    let map = effect_lang_compiler::source_map(source, &out, &format!("{file_name}.ts"), file_name);
    let diagnostics = diagnostics(source, &out.diagnostics);
    json!({ "code": out.code, "map": map, "diagnostics": diagnostics }).to_string()
}

fn diagnostics(source: &str, diags: &[effect_lang_compiler::Diagnostic]) -> Vec<serde_json::Value> {
    diags
        .iter()
        .map(|d| {
            let before = &source[..d.start as usize];
            let line = before.matches('\n').count() + 1;
            let column = before.rsplit('\n').next().map(|l| l.encode_utf16().count()).unwrap_or(0);
            json!({ "message": d.message, "code": d.code, "start": d.start, "end": d.end, "line": line, "column": column })
        })
        .collect()
}
