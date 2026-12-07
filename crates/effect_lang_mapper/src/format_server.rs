//! A language server that only formats `.effect` files, for editors that format through the
//! Language Server Protocol, such as Zed.
//!
//! Like the content mapper, it turns one JSON-RPC message into at most one response; the
//! transport lives in the caller, which also reads the formatter's configuration files.

use std::collections::HashMap;

use effect_lang_compiler::format::{FormatError, config, format};
use serde_json::{Value, json};

use crate::error;

#[derive(Default)]
pub struct FormatServer {
    /// The text of each open document, by URI.
    documents: HashMap<String, String>,
}

impl FormatServer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Handles one JSON-RPC message. Returns the response, or `None` for a notification.
    /// `read` returns the text of a configuration file, or `None` when there is none.
    pub fn handle(
        &mut self,
        message: &str,
        read: &mut dyn FnMut(&str) -> Option<String>,
    ) -> Option<String> {
        let message: Value = match serde_json::from_str(message) {
            Ok(v) => v,
            Err(_) => return Some(error(Value::Null, -32700, "Parse error")),
        };
        let method = message.get("method").and_then(Value::as_str).unwrap_or("");
        let params = message.get("params").cloned().unwrap_or(Value::Null);
        let Some(id) = message.get("id").cloned() else {
            self.notification(method, &params);
            return None;
        };
        let result = match method {
            "initialize" => json!({
                "capabilities": {
                    // Full text on every change.
                    "textDocumentSync": { "openClose": true, "change": 1 },
                    "documentFormattingProvider": true,
                },
                "serverInfo": { "name": "effect-lang-format" },
            }),
            "shutdown" => Value::Null,
            "textDocument/formatting" => match self.formatting(&params, read) {
                Ok(edits) => edits,
                // The editor shows the message, and applies no edit.
                Err(message) => return Some(error(id, -32603, &message)),
            },
            _ => return Some(error(id, -32601, &format!("Method not found: {method}"))),
        };
        Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }).to_string())
    }

    fn notification(&mut self, method: &str, params: &Value) {
        let uri = params
            .pointer("/textDocument/uri")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        match method {
            "textDocument/didOpen" => {
                if let Some(text) = params.pointer("/textDocument/text").and_then(Value::as_str) {
                    self.documents.insert(uri, text.to_string());
                }
            }
            "textDocument/didChange" => {
                let text = params
                    .get("contentChanges")
                    .and_then(Value::as_array)
                    .and_then(|c| c.last())
                    .and_then(|c| c.get("text"))
                    .and_then(Value::as_str);
                if let Some(text) = text {
                    self.documents.insert(uri, text.to_string());
                }
            }
            "textDocument/didClose" => {
                self.documents.remove(&uri);
            }
            _ => {}
        }
    }

    /// One edit that replaces the whole document, none when it is already formatted, and `null`
    /// when it has a syntax error. A bug in the formatter is an error, with its message.
    fn formatting(
        &self,
        params: &Value,
        read: &mut dyn FnMut(&str) -> Option<String>,
    ) -> Result<Value, String> {
        let uri = params
            .pointer("/textDocument/uri")
            .and_then(Value::as_str)
            .unwrap_or("");
        let Some(text) = self.documents.get(uri) else {
            return Ok(Value::Null);
        };
        let path = file_path(uri);
        let (options, _) = config::options_for_file(&path, read);
        Ok(match format(text, &options) {
            Ok(out) if out == *text => json!([]),
            Ok(out) => {
                let last = text.rsplit('\n').next().unwrap_or("");
                let end = json!({
                    "line": text.matches('\n').count(),
                    "character": last.encode_utf16().count(),
                });
                json!([{
                    "range": { "start": { "line": 0, "character": 0 }, "end": end },
                    "newText": out,
                }])
            }
            Err(FormatError::Syntax(_)) => Value::Null,
            Err(FormatError::Bug(bug)) => return Err(bug.render(&path)),
        })
    }
}

/// The path of a `file:` URI: `file:///c%3A/x/a.effect` is `c:/x/a.effect`.
fn file_path(uri: &str) -> String {
    let path = uri.strip_prefix("file://").unwrap_or(uri);
    let mut bytes = Vec::with_capacity(path.len());
    let mut it = path.bytes();
    while let Some(b) = it.next() {
        if b == b'%' {
            let hex: Vec<u8> = it.by_ref().take(2).collect();
            if let Some(v) = std::str::from_utf8(&hex)
                .ok()
                .and_then(|h| u8::from_str_radix(h, 16).ok())
            {
                bytes.push(v);
                continue;
            }
            bytes.push(b);
            bytes.extend(hex);
        } else {
            bytes.push(b);
        }
    }
    let path = String::from_utf8_lossy(&bytes).into_owned();
    // `/c:/x` on Windows.
    match path.as_bytes() {
        [b'/', drive, b':', ..] if drive.is_ascii_alphabetic() => path[1..].to_string(),
        _ => path,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(server: &mut FormatServer, files: &[(&str, &str)], message: Value) -> Value {
        let mut read = |f: &str| {
            files
                .iter()
                .find(|(n, _)| *n == f)
                .map(|(_, t)| t.to_string())
        };
        let out = server.handle(&message.to_string(), &mut read).unwrap();
        serde_json::from_str(&out).unwrap()
    }

    fn notify(server: &mut FormatServer, message: Value) {
        assert!(server.handle(&message.to_string(), &mut |_| None).is_none());
    }

    #[test]
    fn formats_open_documents_with_the_project_options() {
        let mut s = FormatServer::new();
        let init = request(
            &mut s,
            &[],
            json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {} }),
        );
        assert_eq!(
            init["result"]["capabilities"]["documentFormattingProvider"],
            true
        );
        let uri = "file:///p/my%20dir/a.effect";
        notify(
            &mut s,
            json!({ "jsonrpc": "2.0", "method": "textDocument/didOpen", "params": { "textDocument": { "uri": uri, "text": "const a = 1" } } }),
        );
        notify(
            &mut s,
            json!({ "jsonrpc": "2.0", "method": "textDocument/didChange", "params": { "textDocument": { "uri": uri }, "contentChanges": [{ "text": "const a = {x:1}\nf( a )" }] } }),
        );
        let files = [("/p/.prettierrc", r#"{ "semi": true }"#)];
        let r = request(
            &mut s,
            &files,
            json!({ "jsonrpc": "2.0", "id": 2, "method": "textDocument/formatting", "params": { "textDocument": { "uri": uri }, "options": {} } }),
        );
        let edit = &r["result"][0];
        assert_eq!(edit["newText"], "const a = { x: 1 };\nf(a);\n");
        assert_eq!(edit["range"]["end"], json!({ "line": 1, "character": 6 }));
        // A formatted document needs no edits; one with a syntax error gets none.
        notify(
            &mut s,
            json!({ "jsonrpc": "2.0", "method": "textDocument/didChange", "params": { "textDocument": { "uri": uri }, "contentChanges": [{ "text": "const a = 1;\n" }] } }),
        );
        let r = request(
            &mut s,
            &files,
            json!({ "jsonrpc": "2.0", "id": 3, "method": "textDocument/formatting", "params": { "textDocument": { "uri": uri } } }),
        );
        assert_eq!(r["result"], json!([]));
        notify(
            &mut s,
            json!({ "jsonrpc": "2.0", "method": "textDocument/didChange", "params": { "textDocument": { "uri": uri }, "contentChanges": [{ "text": "const = " }] } }),
        );
        let r = request(
            &mut s,
            &files,
            json!({ "jsonrpc": "2.0", "id": 4, "method": "textDocument/formatting", "params": { "textDocument": { "uri": uri } } }),
        );
        assert_eq!(r["result"], Value::Null);
    }

    #[test]
    fn paths_of_uris() {
        assert_eq!(
            file_path("file:///p/my%20dir/a.effect"),
            "/p/my dir/a.effect"
        );
        assert_eq!(file_path("file:///c%3A/x/a.effect"), "c:/x/a.effect");
    }
}
