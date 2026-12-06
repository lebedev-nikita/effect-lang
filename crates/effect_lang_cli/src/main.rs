//! Command-line tools for `.effect` files.

use std::process::ExitCode;

const USAGE: &str = "Usage:
  effect-lang emit <file.effect> [--map]    Print the TypeScript generated for a file.
                                            --map also prints the span map, one mapping per line.
  effect-lang fmt [--check] <files...>      Fix indentation and whitespace in place.
                                            --check only reports files that would change.";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("emit") if args.len() >= 2 => emit(&args[1], args.iter().any(|a| a == "--map")),
        Some("fmt") => {
            let check = args.iter().any(|a| a == "--check");
            let files: Vec<&String> = args[1..].iter().filter(|a| !a.starts_with("--")).collect();
            if files.is_empty() {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
            fmt(&files, check)
        }
        _ => {
            eprintln!("{USAGE}");
            ExitCode::from(2)
        }
    }
}

fn read(file: &str) -> Option<String> {
    match std::fs::read_to_string(file) {
        Ok(s) => Some(s),
        Err(e) => {
            eprintln!("effect-lang: cannot read {file}: {e}");
            None
        }
    }
}

fn emit(file: &str, map: bool) -> ExitCode {
    let Some(src) = read(file) else {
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

fn fmt(files: &[&String], check: bool) -> ExitCode {
    let mut status = ExitCode::SUCCESS;
    for file in files {
        let Some(src) = read(file) else {
            status = ExitCode::FAILURE;
            continue;
        };
        match effect_lang_compiler::format::format(&src) {
            Ok(formatted) if formatted == src => {}
            Ok(formatted) if check => {
                println!("{file}");
                status = ExitCode::FAILURE;
                let _ = formatted;
            }
            Ok(formatted) => {
                if let Err(e) = std::fs::write(file, formatted) {
                    eprintln!("effect-lang: cannot write {file}: {e}");
                    status = ExitCode::FAILURE;
                }
            }
            Err(d) => {
                let (line, col) = line_col(&src, d.start as usize);
                eprintln!("{file}:{line}:{col}: effect{}: {}", d.code, d.message);
                status = ExitCode::FAILURE;
            }
        }
    }
    status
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
