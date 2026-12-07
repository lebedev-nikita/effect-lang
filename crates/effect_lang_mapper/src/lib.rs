//! The content mapper protocol of TypeScript 7.1: JSON-RPC requests in, responses out. The
//! formatting language server for editors is in [`format_server`].
//!
//! The transport (stdio with `Content-Length` framing) lives in the caller; this crate only
//! turns one request into one response. See `typescript/schemas/contentmapper.schema.json`.

pub mod format_server;

use effect_lang_compiler::{Options, compile, project};
use serde_json::{Value, json};

/// `SpanMapFeature.All` and `SpanMapFeature.Formatting` in TypeScript's content mapper schema.
const ALL_FEATURES: u32 = 1_048_575;
const FORMATTING: u32 = 2048;

#[derive(Default)]
pub struct Server {
    utf16: bool,
}

impl Server {
    pub fn new() -> Self {
        Self::default()
    }

    /// Handles one JSON-RPC message. Returns the response, or `None` for a notification.
    /// `read` returns the text of a file, or `None` when there is none; it finds the
    /// `package.json` that service keys start from.
    pub fn handle(
        &mut self,
        message: &str,
        read: &mut dyn FnMut(&str) -> Option<String>,
    ) -> Option<String> {
        let request: Value = match serde_json::from_str(message) {
            Ok(v) => v,
            Err(_) => return Some(error(Value::Null, -32700, "Parse error")),
        };
        let id = request.get("id").cloned()?;
        let method = request.get("method").and_then(Value::as_str).unwrap_or("");
        let params = request.get("params").cloned().unwrap_or(Value::Null);
        let result = match method {
            "initialize" => Ok(self.initialize(&params)),
            // A file's service keys depend on its package, not on its project.
            "openProject" => Ok(json!({})),
            "transform" => self.transform(&params, read),
            "closeProject" => Ok(Value::Null),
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

    fn transform(
        &mut self,
        params: &Value,
        read: &mut dyn FnMut(&str) -> Option<String>,
    ) -> Result<Value, String> {
        let file = params
            .get("fileName")
            .and_then(Value::as_str)
            .ok_or("transform requires fileName")?;
        let content = params
            .get("content")
            .and_then(Value::as_str)
            .ok_or("transform requires content")?;
        let options = Options {
            key_base: project::key_base(file, read),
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

fn error(id: Value, code: i32, message: &str) -> String {
    json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } }).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(p: &str) -> Option<String> {
        (p == "/p/package.json").then(|| r#"{ "name": "app" }"#.to_string())
    }

    #[test]
    fn transforms_a_file() {
        let mut s = Server::new();
        let init = s.handle(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"positionEncodings":["utf-8","utf-16"]}}"#, &mut package).unwrap();
        assert!(init.contains("\"utf-8\""));
        s.handle(r#"{"jsonrpc":"2.0","id":2,"method":"openProject","params":{"configFileName":"/p/src/tsconfig.json","projectHandle":"h","compilerOptions":{}}}"#, &mut package);
        let source = "service Users {\n  fn find(id: string): string\n}\n";
        let request = json!({ "jsonrpc": "2.0", "id": 3, "method": "transform", "params": { "fileName": "/p/src/a.effect", "content": source, "projectHandle": "h" } });
        let r = s.handle(&request.to_string(), &mut package).unwrap();
        let v: Value = serde_json::from_str(&r).unwrap();
        assert_eq!(v["result"]["extension"], ".ts");
        // The key starts from the package, not from the project's tsconfig.json.
        let text = v["result"]["text"].as_str().unwrap();
        assert!(text.contains(r#"("app/src/a/Users")"#), "{text}");
    }

    #[test]
    fn notifications_get_no_response() {
        let mut s = Server::new();
        assert!(
            s.handle(r#"{"jsonrpc":"2.0","method":"exit"}"#, &mut |_| None)
                .is_none()
        );
    }
}
