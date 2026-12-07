//! The code blocks of the documentation, which the tests compile, format and match.
//!
//! In `docs/spec.md`, `docs/language.md` and the agent skill, the info string of a block says
//! what it is:
//!
//! - `ts effect` (or `effect`, in the skill): an Effect Lang module. The first word only gives
//!   the block TypeScript's highlighting.
//! - `ts effect body`: statements of an `fn` body, compiled inside `fn example() { … }`.
//! - `ts output`: a fragment of what the example above it compiles to.
//! - `text diagnostics`: the diagnostics of the example above it, one per line.
//!
//! Other blocks, such as syntax outlines with `…`, are illustrations and are not checked.

#![allow(dead_code)]

use std::path::{Path, PathBuf};

pub struct Block {
    /// The file and the line of the opening fence, for messages.
    pub place: String,
    pub info: String,
    pub text: String,
}

impl Block {
    pub fn is_example(&self) -> bool {
        matches!(
            self.info.as_str(),
            "effect" | "ts effect" | "ts effect body"
        )
    }

    /// The module the example stands for, and how many lines come before the example in it.
    pub fn module(&self) -> (String, u32) {
        if self.info == "ts effect body" {
            (format!("fn example() {{\n{}}}\n", self.text), 1)
        } else {
            (self.text.clone(), 0)
        }
    }
}

/// An example and the blocks that describe it.
pub struct Example<'a> {
    pub code: &'a Block,
    pub outputs: Vec<&'a Block>,
    pub diagnostics: Option<&'a Block>,
}

pub fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The documents whose examples are checked.
pub fn documents() -> Vec<PathBuf> {
    let root = root();
    let skill = root.join("packages/core/skills/effect-lang");
    let mut files = vec![
        root.join("docs/spec.md"),
        root.join("docs/language.md"),
        skill.join("SKILL.md"),
    ];
    let mut refs: Vec<_> = std::fs::read_dir(skill.join("references"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .collect();
    refs.sort();
    files.extend(refs);
    files
}

/// The fenced code blocks of a Markdown file.
pub fn blocks(path: &Path) -> Vec<Block> {
    let text = std::fs::read_to_string(path).unwrap();
    let name = path
        .strip_prefix(root())
        .unwrap_or(path)
        .display()
        .to_string();
    let mut out = Vec::new();
    let mut open: Option<(usize, String, String)> = None;
    for (i, line) in text.lines().enumerate() {
        match &mut open {
            None => {
                if let Some(info) = line.strip_prefix("```") {
                    open = Some((i + 1, info.trim().to_string(), String::new()));
                }
            }
            Some((start, info, body)) => {
                if line.trim_start() == "```" {
                    out.push(Block {
                        place: format!("{name}:{start}"),
                        info: std::mem::take(info),
                        text: std::mem::take(body),
                    });
                    open = None;
                } else {
                    body.push_str(line);
                    body.push('\n');
                }
            }
        }
    }
    out
}

/// The examples of a Markdown file, each with the `ts output` and `text diagnostics` blocks that
/// follow it before the next example.
pub fn examples(blocks: &[Block]) -> Vec<Example<'_>> {
    let mut out: Vec<Example> = Vec::new();
    for b in blocks {
        if b.is_example() {
            out.push(Example {
                code: b,
                outputs: Vec::new(),
                diagnostics: None,
            });
        } else if let Some(last) = out.last_mut() {
            match b.info.as_str() {
                "ts output" => last.outputs.push(b),
                "text diagnostics" => last.diagnostics = Some(b),
                _ => {}
            }
        }
    }
    out
}

/// Every example of every document, except those that are wrong on purpose.
pub fn all_examples() -> Vec<(String, String)> {
    let mut out = Vec::new();
    for doc in documents() {
        let blocks = blocks(&doc);
        for e in examples(&blocks) {
            if e.diagnostics.is_none() {
                out.push((e.code.place.clone(), e.code.text.clone()));
            }
        }
    }
    out
}
