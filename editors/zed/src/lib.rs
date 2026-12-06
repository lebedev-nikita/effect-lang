//! Runs the project's TypeScript 7 language server for `.effect` files. The server type-checks
//! them through the content mapper that the project's tsconfig.json configures.

use zed_extension_api::{self as zed, LanguageServerId, Result, Worktree, serde_json};

struct EffectLang;

impl zed::Extension for EffectLang {
    fn new() -> Self {
        EffectLang
    }

    fn language_server_command(&mut self, _id: &LanguageServerId, worktree: &Worktree) -> Result<zed::Command> {
        let tsc = format!("{}/node_modules/typescript/bin/tsc", worktree.root_path());
        Ok(zed::Command {
            command: zed::node_binary_path()?,
            args: vec![tsc, "--lsp".into(), "--stdio".into()],
            env: vec![],
        })
    }

    fn language_server_initialization_options(
        &mut self,
        _id: &LanguageServerId,
        _worktree: &Worktree,
    ) -> Result<Option<serde_json::Value>> {
        // Content mappers are external programs; the server runs them only when allowed.
        Ok(Some(serde_json::json!({ "runExternalCode": true })))
    }
}

zed::register_extension!(EffectLang);
