//! Command-line tools for `.effect` files.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use effect_lang_compiler::format::config::{self, CONFIG_FILES, Config};
use effect_lang_compiler::format::{FormatOptions, format};

const USAGE: &str = "Usage:
  effect-lang emit <file.effect> [--map]    Print the TypeScript generated for a file.
                                            --map also prints the span map, one mapping per line.
  effect-lang fmt [--check] <paths...>      Format .effect files, or the .effect files in directories,
                                            in place. --check only lists the files that would change.
  effect-lang fmt --stdin-filepath <path>   Format standard input as the file at <path> and print it.

fmt takes its options from the nearest Prettier or Oxfmt configuration.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("emit") if args.len() >= 2 => emit(&args[1], args.iter().any(|a| a == "--map")),
        Some("fmt") => fmt_command(&args[1..]),
        _ => usage(),
    }
}

fn usage() -> ExitCode {
    eprintln!("{USAGE}");
    ExitCode::from(2)
}

fn read(file: &Path) -> Option<String> {
    match std::fs::read_to_string(file) {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("effect-lang: cannot read {}: {e}", file.display());
            None
        }
    }
}

fn emit(file: &str, map: bool) -> ExitCode {
    let Some(src) = read(Path::new(file)) else {
        return ExitCode::FAILURE;
    };
    let out = effect_lang_compiler::compile(&src, &effect_lang_compiler::Options::default());
    print!("{}", out.code);
    if map {
        for m in &out.mappings {
            let orig =
                &src[m.original_start as usize..(m.original_start + m.original_len) as usize];
            println!(
                "// {:?} v{}+{} <- o{}+{} {:?}",
                m.kind, m.virtual_start, m.virtual_len, m.original_start, m.original_len, orig
            );
        }
    }
    let mut failed = false;
    for d in &out.diagnostics {
        let (line, col) = line_col(&src, d.start as usize);
        eprintln!("{file}:{line}:{col}: effect{}: {}", d.code, d.message);
        failed = true;
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn fmt_command(args: &[String]) -> ExitCode {
    let mut check = false;
    let mut stdin_path = None;
    let mut paths = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--check" => check = true,
            "--stdin-filepath" => match it.next() {
                Some(p) => stdin_path = Some(PathBuf::from(p)),
                None => return usage(),
            },
            _ if a.starts_with("--") => return usage(),
            _ => paths.push(PathBuf::from(a)),
        }
    }
    let mut configs = Configs::default();
    if let Some(path) = stdin_path {
        let mut src = String::new();
        if let Err(e) = std::io::stdin().read_to_string(&mut src) {
            eprintln!("effect-lang: cannot read standard input: {e}");
            return ExitCode::FAILURE;
        }
        let options = configs.options_for(&path);
        return match format(&src, &options) {
            Ok(out) => {
                print!("{out}");
                ExitCode::SUCCESS
            }
            Err(diags) => {
                report(&path, &src, &diags);
                ExitCode::FAILURE
            }
        };
    }
    if paths.is_empty() {
        return usage();
    }
    let mut files = Vec::new();
    for p in &paths {
        collect(p, &mut files);
    }
    let mut status = ExitCode::SUCCESS;
    for file in &files {
        let Some(src) = read(file) else {
            status = ExitCode::FAILURE;
            continue;
        };
        let options = configs.options_for(file);
        match format(&src, &options) {
            Ok(out) if out == src => {}
            Ok(_) if check => {
                println!("{}", file.display());
                status = ExitCode::FAILURE;
            }
            Ok(out) => {
                if let Err(e) = std::fs::write(file, out) {
                    eprintln!("effect-lang: cannot write {}: {e}", file.display());
                    status = ExitCode::FAILURE;
                }
            }
            Err(diags) => {
                report(file, &src, &diags);
                status = ExitCode::FAILURE;
            }
        }
    }
    status
}

fn report(file: &Path, src: &str, diags: &[effect_lang_compiler::Diagnostic]) {
    for d in diags {
        let (line, col) = line_col(src, d.start as usize);
        eprintln!(
            "{}:{line}:{col}: effect{}: {}",
            file.display(),
            d.code,
            d.message
        );
    }
}

/// `.effect` files at `path`, which is a file or a directory searched recursively.
fn collect(path: &Path, out: &mut Vec<PathBuf>) {
    if !path.is_dir() {
        out.push(path.to_path_buf());
        return;
    }
    let Ok(entries) = std::fs::read_dir(path) else {
        eprintln!("effect-lang: cannot read {}", path.display());
        return;
    };
    let mut entries: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    entries.sort();
    for p in entries {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if p.is_dir() {
            if !name.starts_with('.') && !matches!(name, "node_modules" | "target" | "dist") {
                collect(&p, out);
            }
        } else if name.ends_with(".effect") {
            out.push(p);
        }
    }
}

/// Configuration files found so far, by directory.
#[derive(Default)]
struct Configs {
    by_dir: HashMap<PathBuf, Option<(PathBuf, Config)>>,
}

impl Configs {
    fn options_for(&mut self, file: &Path) -> FormatOptions {
        let file = std::path::absolute(file).unwrap_or_else(|_| file.to_path_buf());
        let dir = file.parent().unwrap_or(Path::new("/")).to_path_buf();
        match self.find(&dir) {
            Some((config_dir, config)) => {
                let rel = file.strip_prefix(&config_dir).unwrap_or(&file);
                let rel = rel.to_string_lossy().replace('\\', "/");
                config.options_for(&rel)
            }
            None => FormatOptions::default(),
        }
    }

    /// The nearest configuration with formatting options, and its directory.
    fn find(&mut self, dir: &Path) -> Option<(PathBuf, Config)> {
        if let Some(found) = self.by_dir.get(dir) {
            return found.clone();
        }
        let mut found = None;
        for name in CONFIG_FILES {
            let path = dir.join(name);
            if !path.is_file() {
                continue;
            }
            let Some(text) = read(&path) else {
                continue;
            };
            match config::parse(name, &text) {
                Ok(Some(c)) => {
                    found = Some((dir.to_path_buf(), c));
                    break;
                }
                Ok(None) => {}
                Err(e) => eprintln!("effect-lang: ignoring {}: {e}", path.display()),
            }
        }
        if found.is_none()
            && let Some(parent) = dir.parent()
        {
            found = self.find(parent);
        }
        self.by_dir.insert(dir.to_path_buf(), found.clone());
        found
    }
}

fn line_col(src: &str, offset: usize) -> (usize, usize) {
    let before = &src[..offset.min(src.len())];
    let line = before.matches('\n').count() + 1;
    let col = before
        .rsplit('\n')
        .next()
        .map(|l| l.chars().count())
        .unwrap_or(0)
        + 1;
    (line, col)
}
