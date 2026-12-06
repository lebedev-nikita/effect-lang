//! WebAssembly exports for JavaScript hosts: the content mapper and the bundler plugin.

use std::cell::RefCell;

use serde_json::json;
use wasm_bindgen::prelude::*;

thread_local! {
    static SERVER: RefCell<effect_lang_mapper::Server> = RefCell::new(effect_lang_mapper::Server::new());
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
    let diagnostics: Vec<_> = out
        .diagnostics
        .iter()
        .map(|d| {
            let before = &source[..d.start as usize];
            let line = before.matches('\n').count() + 1;
            let column = before.rsplit('\n').next().map(|l| l.encode_utf16().count()).unwrap_or(0);
            json!({ "message": d.message, "code": d.code, "start": d.start, "end": d.end, "line": line, "column": column })
        })
        .collect();
    json!({ "code": out.code, "map": map, "diagnostics": diagnostics }).to_string()
}
