//! `tse emit <file>`: prints the TypeScript generated for a `.effect` file.

use std::process::ExitCode;

const USAGE: &str = "Usage: tse emit <file.effect> [--map]\n\nPrints the TypeScript generated for a TSE file.\n  --map  also print the span map, one mapping per line";

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (Some(cmd), Some(file)) = (args.first(), args.get(1)) else {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    };
    if cmd != "emit" {
        eprintln!("{USAGE}");
        return ExitCode::from(2);
    }
    let src = match std::fs::read_to_string(file) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("tse: cannot read {file}: {e}");
            return ExitCode::FAILURE;
        }
    };
    let out = tse_compiler::compile(&src, &tse_compiler::Options::default());
    print!("{}", out.code);
    if args.iter().any(|a| a == "--map") {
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
        eprintln!("{file}:{line}:{col}: tse{}: {}", d.code, d.message);
        failed = true;
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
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
