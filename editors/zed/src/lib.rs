//! Runs two language servers for `.effect` files from the project's dependencies: TypeScript 7,
//! which type-checks them through the content mapper that the project's tsconfig.json
//! configures, and the formatter of `@effect-lang/content-mapper`.

use zed_extension_api::{self as zed, LanguageServerId, Result, Worktree, serde_json};

struct EffectLang;

impl zed::Extension for EffectLang {
    fn new() -> Self {
        EffectLang
    }

    fn language_server_command(
        &mut self,
        id: &LanguageServerId,
        worktree: &Worktree,
    ) -> Result<zed::Command> {
        let root = worktree.root_path();
        if id.as_ref() == "effect-lang-format" {
            // The server is TypeScript run directly, which needs a Node.js that strips types, as
            // the content mapper does; prefer the project's own.
            let node = match worktree.which("node") {
                Some(node) => node,
                None => zed::node_binary_path()?,
            };
            let server =
                format!("{root}/node_modules/@effect-lang/content-mapper/dist/bin/+format-server.js");
            return Ok(zed::Command {
                command: node,
                args: vec![server],
                env: vec![],
            });
        }
        let tsc = format!("{root}/node_modules/typescript/bin/tsc");
        Ok(zed::Command {
            command: zed::node_binary_path()?,
            args: vec![tsc, "--lsp".into(), "--stdio".into()],
            env: vec![],
        })
    }

    fn language_server_initialization_options(
        &mut self,
        id: &LanguageServerId,
        _worktree: &Worktree,
    ) -> Result<Option<serde_json::Value>> {
        if id.as_ref() == "effect-lang-format" {
            return Ok(None);
        }
        // Content mappers are external programs; the server runs them only when allowed.
        Ok(Some(serde_json::json!({ "runExternalCode": true })))
    }
}

zed::register_extension!(EffectLang);
