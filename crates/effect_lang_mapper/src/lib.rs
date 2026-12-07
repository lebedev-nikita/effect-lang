//! The content mapper protocol of TypeScript 7.1: JSON-RPC requests in, responses out. The
//! formatting language server for editors is in [`format_server`].
//!
//! The transport (stdio with `Content-Length` framing) lives in the caller; this crate only
//! turns one request into one response. See `typescript/schemas/contentmapper.schema.json`.

pub mod format_server;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use effect_lang_compiler::{Options, compile};
use serde_json::{Value, json};

/// `SpanMapFeature.All` and `SpanMapFeature.Formatting` in TypeScript's content mapper schema.
const ALL_FEATURES: u32 = 1_048_575;
const FORMATTING: u32 = 2048;

#[derive(Default)]
pub struct Server {
    utf16: bool,
    projects: HashMap<String, PathBuf>,
}

impl Server {
    pub fn new() -> Self {
        Self::default()
    }

    /// Handles one JSON-RPC message. Returns the response, or `None` for a notification.
    pub fn handle(&mut self, message: &str) -> Option<String> {
        let request: Value = match serde_json::from_str(message) {
            Ok(v) => v,
            Err(_) => return Some(error(Value::Null, -32700, "Parse error")),
        };
        let id = request.get("id").cloned()?;
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => Ok(self.initialize(&params)),
            "openProject" => self.open_project(&params),
            "transform" => self.transform(&params),
            "closeProject" => {
                if let Some(h) = params.get("projectHandle").and_then(Value::as_str) {
                    self.projects.remove(h);
                }
                Ok(Value::Null)
            }
            _ => return Some(error(id, -32601, &format!("Method not found: {method}"))),
        };
        Some(match result {
            Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }).to_string(),
            Err(e) => error(id, -32602, &e),
        })
    }

    fn initialize(&mut self, params: &Value) -> Value {
        let offered: Vec<&str> = params
            .get("positionEncodings")
            .and_then(Value::as_array)
            .map(|a| a.iter().filter_map(Value::as_str).collect())
            .unwrap_or_default();
        self.utf16 = !offered.contains(&"utf-8") && offered.contains(&"utf-16");
        json!({ "positionEncoding": if self.utf16 { "utf-16" } else { "utf-8" }, "diagnosticSource": "effect" })
    }

    fn open_project(&mut self, params: &Value) -> Result<Value, String> {
        let handle = params
            .get("projectHandle")
            .and_then(Value::as_str)
            .ok_or("openProject requires projectHandle")?;
        let config = params
            .get("configFileName")
            .and_then(Value::as_str)
            .unwrap_or("");
        let root = Path::new(config)
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        self.projects.insert(handle.to_string(), root);
        Ok(json!({}))
    }

    fn transform(&mut self, params: &Value) -> Result<Value, String> {
        let file = params
            .get("fileName")
            .and_then(Value::as_str)
            .ok_or("transform requires fileName")?;
        let content = params
            .get("content")
            .and_then(Value::as_str)
            .ok_or("transform requires content")?;
        let handle = params
            .get("projectHandle")
            .and_then(Value::as_str)
            .unwrap_or("");
        let root = self.projects.get(handle).cloned().unwrap_or_default();
        let options = Options {
            key_base: key_base(&root, Path::new(file)),
        };
        let out = compile(content, &options);
        let conv = |text: &str, offset: u32| -> u32 {
            if self.utf16 {
                text[..offset as usize].encode_utf16().count() as u32
            } else {
                offset
            }
        };
        let mappings: Vec<Value> = out
            .mappings
            .iter()
            .map(|m| {
                let vs = conv(&out.code, m.virtual_start);
                let ve = conv(&out.code, m.virtual_start + m.virtual_len);
                let os = conv(content, m.original_start);
                let oe = conv(content, m.original_start + m.original_len);
                // TypeScript would format generated code and write it back through the verbatim
                // spans, so no span takes part in formatting; the other editor features stay on.
                let features = m.features.unwrap_or(ALL_FEATURES) & !FORMATTING;
                let entry = vec![
                    json!(vs),
                    json!(ve - vs),
                    json!(os),
                    json!(oe - os),
                    json!(m.kind as u8),
                    json!(features),
                ];
                Value::Array(entry)
            })
            .collect();
        let diagnostics: Vec<Value> = out
            .diagnostics
            .iter()
            .map(|d| {
                let s = conv(content, d.start);
                let e = conv(content, d.end);
                json!({ "messageText": d.message, "start": s, "length": e - s, "code": d.code })
            })
            .collect();
        Ok(
            json!({ "text": out.code, "extension": ".ts", "mappings": mappings, "diagnostics": diagnostics }),
        )
    }
}

/// The module path of `file` relative to `root`, without its extension: `src/users`.
pub fn key_base(root: &Path, file: &Path) -> String {
    let rel = file.strip_prefix(root).unwrap_or(file);
    let rel = rel.with_extension("");
    rel.components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => s.to_str(),
            _ => None,
        })
        .collect::<Vec<_>>()
        .join("/")
}

fn error(id: Value, code: i32, message: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn transforms_a_file() {
        let mut s = Server::new();
        let init = s.handle(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"positionEncodings":["utf-8","utf-16"]}}"#).unwrap();
        assert!(init.contains("\"utf-8\""));
        s.handle(r#"{"jsonrpc":"2.0","id":2,"method":"openProject","params":{"configFileName":"/p/tsconfig.json","projectHandle":"h","compilerOptions":{}}}"#);
        let r = s
            .handle(r#"{"jsonrpc":"2.0","id":3,"method":"transform","params":{"fileName":"/p/src/a.effect","content":"const a = 1\n","projectHandle":"h"}}"#)
            .unwrap();
        let v: Value = serde_json::from_str(&r).unwrap();
        assert_eq!(v["result"]["extension"], ".ts");
        assert!(
            v["result"]["text"]
                .as_str()
                .unwrap()
                .contains("const a = 1")
        );
    }

    #[test]
    fn key_base_is_relative_without_extension() {
        assert_eq!(
            key_base(Path::new("/p"), Path::new("/p/src/users.effect")),
            "src/users"
        );
    }

    #[test]
    fn notifications_get_no_response() {
        let mut s = Server::new();
        assert!(s.handle(r#"{"jsonrpc":"2.0","method":"exit"}"#).is_none());
    }
}
