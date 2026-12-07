//! Formatting options taken from the project's Prettier or Oxfmt configuration.
//!
//! Effect Lang has no configuration file of its own. The options that Prettier and Oxfmt share
//! with this formatter are read from their files; everything else in them is ignored. Finding the
//! file on disk is up to the caller: see [`CONFIG_FILES`].

use super::{FormatOptions, TrailingComma};
use crate::scanner::{Token, TokenKind, tokenize};

/// File names to look for, in order, in the directory of a formatted file and then in each
/// parent directory. The first file that has formatting options applies.
pub const CONFIG_FILES: &[&str] = &[
    ".oxfmtrc.json",
    ".oxfmtrc.jsonc",
    "oxfmt.config.ts",
    "oxfmt.config.mts",
    "vite.config.ts",
    "vite.config.mts",
    "vite.config.js",
    "vite.config.mjs",
    "vite.config.cts",
    "vite.config.cjs",
    ".prettierrc",
    ".prettierrc.json",
    ".prettierrc.json5",
    ".prettierrc.yaml",
    ".prettierrc.yml",
    ".prettierrc.toml",
    ".prettierrc.js",
    ".prettierrc.mjs",
    ".prettierrc.cjs",
    ".prettierrc.ts",
    ".prettierrc.mts",
    ".prettierrc.cts",
    "prettier.config.js",
    "prettier.config.mjs",
    "prettier.config.cjs",
    "prettier.config.ts",
    "prettier.config.mts",
    "prettier.config.cts",
    "package.json",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Prettier,
    Oxfmt,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Value>),
    Obj {
        props: Vec<(String, Value)>,
        /// The source text of entries that are not `key: value`, such as `...shared`.
        unread: Vec<String>,
    },
    /// Anything that is not a literal, such as a variable or a call.
    Other,
}

impl Value {
    fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj { props, .. } => props.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    fn strings(&self) -> Vec<String> {
        match self {
            Value::Str(s) => vec![s.clone()],
            Value::Arr(items) => items
                .iter()
                .filter_map(|v| match v {
                    Value::Str(s) => Some(s.clone()),
                    _ => None,
                })
                .collect(),
            _ => vec![],
        }
    }
}

/// The formatting options of a Prettier or Oxfmt configuration file.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub tool: Tool,
    options: Value,
    overrides: Vec<Override>,
    /// What the file sets that could not be read, such as a spread in the `fmt` block.
    pub warnings: Vec<String>,
}

/// The keys this formatter reads from an options object, and from an override.
const OPTIONS: &[&str] = &[
    "printWidth",
    "tabWidth",
    "useTabs",
    "semi",
    "singleQuote",
    "trailingComma",
    "overrides",
];
const OVERRIDE: &[&str] = &["files", "excludeFiles", "options"];

/// A warning for each entry of the options object `v` that could not be read: one that is not
/// `key: value`, such as a spread, or one of `keys` whose value is not a literal. `place` names
/// the object.
fn warnings(v: &Value, keys: &[&str], place: &str) -> Vec<String> {
    let Value::Obj { props, unread } = v else {
        return vec![];
    };
    let mut out: Vec<String> = unread
        .iter()
        .map(|e| format!("ignoring `{e}` in {place}: only literal options are read"))
        .collect();
    for (k, v) in props {
        if keys.contains(&k.as_str()) && *v == Value::Other {
            out.push(format!(
                "ignoring `{k}` in {place}: only literal options are read"
            ));
        }
    }
    if keys == OPTIONS
        && let Some(Value::Arr(items)) = v.get("overrides")
    {
        for ov in items {
            out.extend(warnings(ov, OVERRIDE, "an override"));
            if let Some(options) = ov.get("options") {
                out.extend(warnings(options, OPTIONS, "the options of an override"));
            }
        }
    }
    out
}

#[derive(Debug, Clone, PartialEq)]
struct Override {
    files: Vec<String>,
    exclude: Vec<String>,
    options: Value,
}

impl Config {
    /// The options for a file at `path`, relative to the directory of the configuration file
    /// and written with `/`. Options that the file does not set keep their defaults, except the
    /// line width, which defaults to that of the tool: 80 for Prettier and 100 for Oxfmt.
    pub fn options_for(&self, path: &str) -> FormatOptions {
        let mut o = FormatOptions {
            print_width: match self.tool {
                Tool::Prettier => 80,
                Tool::Oxfmt => 100,
            },
            ..FormatOptions::default()
        };
        apply(&mut o, &self.options);
        let path = path.trim_start_matches("./");
        for ov in &self.overrides {
            let hit = ov.files.iter().any(|g| glob_match(g, path))
                && !ov.exclude.iter().any(|g| glob_match(g, path));
            if hit {
                apply(&mut o, &ov.options);
            }
        }
        o
    }
}

fn apply(o: &mut FormatOptions, v: &Value) {
    let num = |key: &str| match v.get(key) {
        Some(Value::Num(n)) if *n >= 0.0 => Some(*n as usize),
        _ => None,
    };
    let flag = |key: &str| match v.get(key) {
        Some(Value::Bool(b)) => Some(*b),
        _ => None,
    };
    if let Some(n) = num("printWidth") {
        o.print_width = n;
    }
    if let Some(n) = num("tabWidth") {
        o.tab_width = n;
    }
    if let Some(b) = flag("useTabs") {
        o.use_tabs = b;
    }
    if let Some(b) = flag("semi") {
        o.semi = b;
    }
    if let Some(b) = flag("singleQuote") {
        o.single_quote = b;
    }
    if let Some(Value::Str(s)) = v.get("trailingComma") {
        match s.as_str() {
            "all" => o.trailing_comma = TrailingComma::All,
            "es5" => o.trailing_comma = TrailingComma::Es5,
            "none" => o.trailing_comma = TrailingComma::None,
            _ => {}
        }
    }
}

/// The options for the file at `path`, an absolute path with `/` or `\\` separators: those of the
/// nearest configuration file in its directory or a parent directory, as listed in
/// [`CONFIG_FILES`]. `read` returns the text of a file, or `None` when there is none. Also
/// returns a message for each configuration file that could not be read.
pub fn options_for_file(
    path: &str,
    read: &mut dyn FnMut(&str) -> Option<String>,
) -> (FormatOptions, Vec<String>) {
    let path = path.replace('\\', "/");
    let mut problems = Vec::new();
    let mut dir = path.rfind('/').map_or("", |i| &path[..i]);
    loop {
        for name in CONFIG_FILES {
            let file = format!("{dir}/{name}");
            let Some(text) = read(&file) else {
                continue;
            };
            match parse(name, &text) {
                Ok(Some(config)) => {
                    problems.extend(config.warnings.iter().map(|w| format!("{file}: {w}")));
                    let rel = path[dir.len()..].trim_start_matches('/');
                    return (config.options_for(rel), problems);
                }
                Ok(None) => {}
                Err(e) => problems.push(format!("ignoring {file}: {e}")),
            }
        }
        match dir.rfind('/') {
            Some(i) => dir = &dir[..i],
            None => return (FormatOptions::default(), problems),
        }
    }
}

/// Reads a configuration file. Returns `None` when the file exists but has no formatting
/// options, such as a `package.json` without a `prettier` key or a `vite.config.ts` without a
/// `fmt` block.
pub fn parse(file_name: &str, text: &str) -> Result<Option<Config>, String> {
    let tool = if file_name.starts_with(".oxfmtrc")
        || file_name.starts_with("oxfmt.config")
        || file_name.starts_with("vite.config")
    {
        Tool::Oxfmt
    } else {
        Tool::Prettier
    };
    let script = [".js", ".mjs", ".cjs", ".ts", ".mts", ".cts"]
        .iter()
        .any(|e| file_name.ends_with(e));
    let mut place = "the options";
    let root = if file_name == "package.json" {
        match js_value_at_start(text)?.get("prettier") {
            Some(v @ Value::Obj { .. }) => v.clone(),
            Some(Value::Str(name)) => {
                return Err(format!(
                    "the shared configuration \"{name}\" is not supported"
                ));
            }
            _ => return Ok(None),
        }
    } else if file_name.starts_with("vite.config") {
        match vite_fmt(text)? {
            Some(v) => {
                place = "the fmt block";
                v
            }
            None => return Ok(None),
        }
    } else if script {
        place = "the default export";
        default_export(text)?.ok_or("the default export is not an object literal")?
    } else if file_name.ends_with(".yaml")
        || file_name.ends_with(".yml")
        || (file_name == ".prettierrc" && !text.trim_start().starts_with('{'))
    {
        simple_lines(text, ':')
    } else if file_name.ends_with(".toml") {
        simple_lines(text, '=')
    } else {
        js_value_at_start(text)?
    };
    if !matches!(root, Value::Obj { .. }) {
        return Err("the options are not an object".into());
    }
    let overrides = match root.get("overrides") {
        Some(Value::Arr(items)) => items
            .iter()
            .filter_map(|ov| {
                let options = ov.get("options")?.clone();
                Some(Override {
                    files: ov.get("files").map(Value::strings).unwrap_or_default(),
                    exclude: ov
                        .get("excludeFiles")
                        .map(Value::strings)
                        .unwrap_or_default(),
                    options,
                })
            })
            .collect(),
        _ => vec![],
    };
    Ok(Some(Config {
        tool,
        warnings: warnings(&root, OPTIONS, place),
        options: root,
        overrides,
    }))
}

// -------------------------------------------------------------------- literal values

struct Reader<'a> {
    src: &'a str,
    toks: Vec<Token>,
    i: usize,
}

impl<'a> Reader<'a> {
    fn new(src: &'a str) -> Result<Self, String> {
        let toks = tokenize(src, 0, src.len()).map_err(|d| d.message)?;
        Ok(Reader { src, toks, i: 0 })
    }

    fn text(&self, i: usize) -> &'a str {
        let t = self.toks[i.min(self.toks.len() - 1)];
        &self.src[t.start as usize..t.end as usize]
    }

    fn kind(&self, i: usize) -> TokenKind {
        self.toks[i.min(self.toks.len() - 1)].kind
    }

    /// The source text of tokens `from..to`, shortened to its first line.
    fn source(&self, from: usize, to: usize) -> String {
        let (a, b) = (self.toks[from].start, self.toks[to - 1].end);
        let text = &self.src[a as usize..b as usize];
        match text.split_once('\n') {
            Some((first, _)) => format!("{}…", first.trim_end()),
            None => text.to_string(),
        }
    }

    fn is(&self, text: &str) -> bool {
        self.kind(self.i) != TokenKind::Eof && self.text(self.i) == text
    }

    /// Skips one expression, stopping at `,` or a closing bracket at depth zero.
    fn skip(&mut self) {
        let mut depth = 0i32;
        while self.kind(self.i) != TokenKind::Eof {
            let t = self.text(self.i);
            if depth == 0 && matches!(t, "," | "}" | "]" | ")") {
                return;
            }
            match t {
                "{" | "[" | "(" => depth += 1,
                "}" | "]" | ")" => depth -= 1,
                _ => {}
            }
            self.i += 1;
        }
    }

    fn value(&mut self) -> Value {
        let k = self.kind(self.i);
        let t = self.text(self.i);
        match (k, t) {
            (TokenKind::Punct, "{") => {
                self.i += 1;
                let mut props = Vec::new();
                let mut unread = Vec::new();
                while !self.is("}") && self.kind(self.i) != TokenKind::Eof {
                    let key = match self.kind(self.i) {
                        TokenKind::Ident | TokenKind::Number => Some(self.text(self.i).to_string()),
                        TokenKind::String => Some(unquote(self.text(self.i))),
                        _ => None,
                    };
                    match key {
                        Some(key) if self.text(self.i + 1) == ":" => {
                            self.i += 2;
                            let v = self.value();
                            props.push((key, v));
                        }
                        _ => {
                            let start = self.i;
                            self.skip();
                            if self.i > start {
                                unread.push(self.source(start, self.i));
                            }
                        }
                    }
                    if self.is(",") {
                        self.i += 1;
                    } else if !self.is("}") {
                        self.skip();
                        if self.is(",") {
                            self.i += 1;
                        }
                    }
                }
                self.i += 1;
                Value::Obj { props, unread }
            }
            (TokenKind::Punct, "[") => {
                self.i += 1;
                let mut items = Vec::new();
                while !self.is("]") && self.kind(self.i) != TokenKind::Eof {
                    items.push(self.value());
                    if self.is(",") {
                        self.i += 1;
                    } else if !self.is("]") {
                        self.skip();
                    }
                }
                self.i += 1;
                Value::Arr(items)
            }
            (TokenKind::String, _) => {
                self.i += 1;
                self.end_of_value(Value::Str(unquote(t)))
            }
            (TokenKind::Template, _) if !t.contains("${") => {
                self.i += 1;
                self.end_of_value(Value::Str(t[1..t.len() - 1].to_string()))
            }
            (TokenKind::Number, _) => {
                self.i += 1;
                self.end_of_value(t.parse().map(Value::Num).unwrap_or(Value::Other))
            }
            (TokenKind::Punct, "-") if self.kind(self.i + 1) == TokenKind::Number => {
                let n: Option<f64> = self.text(self.i + 1).parse().ok();
                self.i += 2;
                self.end_of_value(n.map(|n| Value::Num(-n)).unwrap_or(Value::Other))
            }
            (TokenKind::Ident, "true" | "false") => {
                self.i += 1;
                self.end_of_value(Value::Bool(t == "true"))
            }
            _ => {
                self.skip();
                Value::Other
            }
        }
    }

    /// A literal followed by more of an expression, as in `"a" + b`, is not a literal.
    fn end_of_value(&mut self, v: Value) -> Value {
        if self.kind(self.i) == TokenKind::Eof || matches!(self.text(self.i), "," | "}" | "]" | ";")
        {
            v
        } else {
            self.skip();
            Value::Other
        }
    }

    /// The index of the token after `name` in `const name =`.
    fn find_binding(&self, name: &str) -> Option<usize> {
        (0..self.toks.len().saturating_sub(3))
            .find(|&i| {
                matches!(self.text(i), "const" | "let" | "var")
                    && self.text(i + 1) == name
                    && self.text(i + 2) == "="
            })
            .map(|i| i + 3)
    }

    /// The value at token `i`, through `defineConfig(…)` and a variable it names.
    fn resolve(&mut self, mut i: usize) -> Option<Value> {
        for _ in 0..4 {
            if self.kind(i) == TokenKind::Ident && self.text(i + 1) == "(" {
                i += 2;
                continue;
            }
            if self.kind(i) == TokenKind::Ident {
                let name = self.text(i).to_string();
                i = self.find_binding(&name)?;
                continue;
            }
            self.i = i;
            return match self.value() {
                v @ Value::Obj { .. } => Some(v),
                _ => None,
            };
        }
        None
    }
}

fn unquote(raw: &str) -> String {
    let inner = &raw[1..raw.len() - 1];
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n') => out.push('\n'),
                Some('t') => out.push('\t'),
                Some(n) => out.push(n),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn js_value_at_start(text: &str) -> Result<Value, String> {
    let mut r = Reader::new(text)?;
    Ok(r.value())
}

/// The string at `key` of the JSON object in `text`, such as the `name` of a `package.json`.
pub(crate) fn json_string(text: &str, key: &str) -> Option<String> {
    match js_value_at_start(text).ok()?.get(key)? {
        Value::Str(s) => Some(s.clone()),
        _ => None,
    }
}

/// The object a module exports by default: `export default {…}`, `export default
/// defineConfig({…})`, `module.exports = {…}`, or a variable holding one of them.
fn default_export(text: &str) -> Result<Option<Value>, String> {
    let mut r = Reader::new(text)?;
    let n = r.toks.len();
    let start = (0..n.saturating_sub(1))
        .find(|&i| r.text(i) == "export" && r.text(i + 1) == "default")
        .map(|i| i + 2)
        .or_else(|| {
            (0..n.saturating_sub(3))
                .find(|&i| {
                    r.text(i) == "module"
                        && r.text(i + 1) == "."
                        && r.text(i + 2) == "exports"
                        && r.text(i + 3) == "="
                })
                .map(|i| i + 4)
        });
    Ok(start.and_then(|i| r.resolve(i)))
}

/// The `fmt` block of a Vite+ configuration.
fn vite_fmt(text: &str) -> Result<Option<Value>, String> {
    if let Some(root) = default_export(text)? {
        match root.get("fmt") {
            Some(v @ Value::Obj { .. }) => return Ok(Some(v.clone())),
            Some(_) => return Err("the fmt block is not an object literal".into()),
            None => {}
        }
    }
    // The configuration is built by a function: look for `fmt: {` anywhere.
    let mut r = Reader::new(text)?;
    let n = r.toks.len();
    let at = (0..n.saturating_sub(2)).find(|&i| {
        r.kind(i) == TokenKind::Ident
            && r.text(i) == "fmt"
            && r.text(i + 1) == ":"
            && r.text(i + 2) == "{"
    });
    Ok(at.map(|i| {
        r.i = i + 2;
        r.value()
    }))
}

/// `key: value` or `key = value` lines of a YAML or TOML file, without nesting.
fn simple_lines(text: &str, sep: char) -> Value {
    let mut props = Vec::new();
    for line in text.lines() {
        if line.starts_with([' ', '\t', '#', '[', '-']) {
            continue;
        }
        let Some((k, v)) = line.split_once(sep) else {
            continue;
        };
        let v = v.split(" #").next().unwrap_or("").trim();
        let value = match v {
            "true" => Value::Bool(true),
            "false" => Value::Bool(false),
            _ if v.starts_with('"') || v.starts_with('\'') => {
                Value::Str(v[1..v.len().max(2) - 1].to_string())
            }
            _ => v
                .parse()
                .map(Value::Num)
                .unwrap_or(Value::Str(v.to_string())),
        };
        props.push((k.trim().trim_matches('"').to_string(), value));
    }
    Value::Obj {
        props,
        unread: vec![],
    }
}

// -------------------------------------------------------------------- globs

/// Matches a path against a glob with `*`, `**`, `?` and `{a,b}`. A pattern without `/`
/// matches the file name, as in Prettier.
pub fn glob_match(pattern: &str, path: &str) -> bool {
    let pattern = pattern.trim_start_matches("./");
    for p in expand_braces(pattern) {
        let target = if p.contains('/') {
            path
        } else {
            path.rsplit('/').next().unwrap_or(path)
        };
        if match_here(p.as_bytes(), target.as_bytes()) {
            return true;
        }
    }
    false
}

fn expand_braces(p: &str) -> Vec<String> {
    let Some(open) = p.find('{') else {
        return vec![p.to_string()];
    };
    let Some(close) = p[open..].find('}').map(|c| open + c) else {
        return vec![p.to_string()];
    };
    let (head, alts, tail) = (&p[..open], &p[open + 1..close], &p[close + 1..]);
    alts.split(',')
        .flat_map(|a| expand_braces(&format!("{head}{a}{tail}")))
        .collect()
}

fn match_here(p: &[u8], s: &[u8]) -> bool {
    if p.is_empty() {
        return s.is_empty();
    }
    if p.starts_with(b"**") {
        let rest = p[2..].strip_prefix(b"/").unwrap_or(&p[2..]);
        // `**` stands for any number of whole path segments.
        if rest.is_empty() || match_here(rest, s) {
            return true;
        }
        return (0..s.len()).any(|i| s[i] == b'/' && match_here(rest, &s[i + 1..]));
    }
    match p[0] {
        b'*' => (0..=s.len())
            .take_while(|&i| i == 0 || s[i - 1] != b'/')
            .any(|i| match_here(&p[1..], &s[i..])),
        b'?' => !s.is_empty() && s[0] != b'/' && match_here(&p[1..], &s[1..]),
        c => !s.is_empty() && s[0] == c && match_here(&p[1..], &s[1..]),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn options_for_file_takes_the_nearest_configuration() {
        let files = [
            ("/p/.prettierrc", r#"{ "printWidth": 60 }"#),
            ("/p/sub/package.json", r#"{ "name": "sub" }"#),
            ("/p/other/.oxfmtrc.json", r#"{ "semi": false }"#),
        ];
        let mut read = |f: &str| {
            files
                .iter()
                .find(|(n, _)| *n == f)
                .map(|(_, t)| t.to_string())
        };
        let (o, problems) = super::options_for_file("/p/sub/a.effect", &mut read);
        assert_eq!(o.print_width, 60);
        assert!(problems.is_empty());
        let mut read = |f: &str| {
            (f == "/q/vite.config.ts")
                .then(|| "export default { fmt: { ...shared, semi: true } }".to_string())
        };
        let (o, problems) = super::options_for_file("/q/a.effect", &mut read);
        assert!(o.semi);
        assert_eq!(
            problems,
            [
                "/q/vite.config.ts: ignoring `...shared` in the fmt block: only literal options are read"
            ]
        );
        let (o, _) = super::options_for_file("/p/other/a.effect", &mut read);
        assert_eq!((o.print_width, o.semi), (100, false));
        let (o, _) = super::options_for_file("C:\\q\\a.effect", &mut read);
        assert_eq!(o.print_width, super::FormatOptions::default().print_width);
    }

    use super::*;

    #[test]
    fn globs() {
        assert!(glob_match("*.effect", "src/a.effect"));
        assert!(glob_match("**/*.effect", "src/deep/a.effect"));
        assert!(glob_match("**/*.effect", "a.effect"));
        assert!(glob_match("src/**", "src/a/b.effect"));
        assert!(!glob_match("src/*.effect", "src/a/b.effect"));
        assert!(glob_match("*.{ts,effect}", "a.effect"));
    }

    #[test]
    fn prettier_json_with_overrides() {
        let c = parse(
            ".prettierrc",
            r#"{ "semi": false, "singleQuote": true, "overrides": [{ "files": "*.effect", "options": { "printWidth": 120 } }] }"#,
        )
        .unwrap()
        .unwrap();
        let o = c.options_for("src/a.effect");
        assert_eq!((o.print_width, o.single_quote, o.semi), (120, true, false));
        assert_eq!(c.options_for("a.ts").print_width, 80);
    }

    #[test]
    fn prettier_yaml_and_package_json() {
        let c = parse(".prettierrc", "tabWidth: 4\nuseTabs: true\n")
            .unwrap()
            .unwrap();
        let o = c.options_for("a.effect");
        assert_eq!((o.tab_width, o.use_tabs), (4, true));
        let c = parse(
            "package.json",
            r#"{ "name": "x", "prettier": { "trailingComma": "es5" } }"#,
        )
        .unwrap()
        .unwrap();
        assert_eq!(c.options_for("a.effect").trailing_comma, TrailingComma::Es5);
        assert_eq!(parse("package.json", r#"{ "name": "x" }"#).unwrap(), None);
    }

    #[test]
    fn oxfmt_and_vite_plus() {
        let c = parse(".oxfmtrc.jsonc", "{\n  // comment\n  \"semi\": true,\n}")
            .unwrap()
            .unwrap();
        let o = c.options_for("a.effect");
        assert_eq!((o.print_width, o.semi), (100, true));
        let vite = "import { defineConfig } from 'vite-plus'\nexport default defineConfig({\n  plugins: [x()],\n  fmt: { printWidth: 120, singleQuote: true },\n})\n";
        let o = parse("vite.config.ts", vite)
            .unwrap()
            .unwrap()
            .options_for("a.effect");
        assert_eq!((o.print_width, o.single_quote), (120, true));
        let none = "export default defineConfig({ test: {} })";
        assert_eq!(parse("vite.config.ts", none).unwrap(), None);
        // What the reader cannot read is dropped with a warning, and the rest applies.
        let spread = "import { formatConfig } from './format.js'\nconst width = 80\nexport default defineConfig({\n  plugins: [x()],\n  fmt: { ...formatConfig, printWidth: width, singleQuote: true, semi },\n})\n";
        let c = parse("vite.config.ts", spread).unwrap().unwrap();
        assert!(c.options_for("a.effect").single_quote);
        assert_eq!(
            c.warnings,
            [
                "ignoring `...formatConfig` in the fmt block: only literal options are read",
                "ignoring `semi` in the fmt block: only literal options are read",
                "ignoring `printWidth` in the fmt block: only literal options are read",
            ]
        );
        let overrides = "export default { overrides: [{ files: '*.effect', options: shared }, { files: ['*.ts'], options: { ...more } }] }";
        assert_eq!(
            parse("prettier.config.js", overrides)
                .unwrap()
                .unwrap()
                .warnings,
            [
                "ignoring `options` in an override: only literal options are read",
                "ignoring `...more` in the options of an override: only literal options are read",
            ]
        );
        let js = "const config = { tabWidth: 4 }\nexport default config\n";
        assert_eq!(
            parse("prettier.config.js", js)
                .unwrap()
                .unwrap()
                .options_for("a.effect")
                .tab_width,
            4
        );
    }
}
