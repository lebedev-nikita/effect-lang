//! The examples of the documentation are tests (decision D3 of `docs/spec.md`). Each example
//! compiles with no diagnostics, or with exactly those of the `text diagnostics` block after it,
//! and contains every `ts output` block after it. `common` describes the blocks.

mod common;

use common::{blocks, documents, examples};
use effect_lang_compiler::diagnostics::line_column;
use effect_lang_compiler::{Options, compile};

/// The examples are compiled as `src/main.effect` of a package named `app`.
fn options() -> Options {
    Options {
        key_base: "app/src/main".into(),
    }
}

/// Removes the comments that explain a line: `//` after two spaces at the end of a line.
fn without_notes(expected: &str) -> String {
    expected
        .lines()
        .map(|l| match l.find("  // ") {
            Some(i) => l[..i].trim_end(),
            None => l.trim_end(),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// Whether `pieces`, in order, occur in `text` from `from` on, the first of them at `from` when
/// `anchored`. The text between two pieces is what a `…` stands for.
fn occurs(text: &str, from: usize, pieces: &[&str], anchored: bool) -> bool {
    let Some((first, rest)) = pieces.split_first() else {
        return true;
    };
    if anchored {
        return text[from..].starts_with(first) && occurs(text, from + first.len(), rest, false);
    }
    let mut at = from;
    while let Some(i) = text[at..].find(first) {
        let start = at + i;
        if occurs(text, start + first.len(), rest, false) {
            return true;
        }
        at = start + text[start..].chars().next().map_or(1, char::len_utf8);
    }
    false
}

/// Whether `output` contains the fragment `expected`, in which `…` matches any text, together
/// with the spaces and line breaks around it, so that `{ … }` stands for a body of many lines.
fn contains_fragment(output: &str, expected: &str) -> bool {
    let expected = without_notes(expected);
    let expected = expected.trim_matches('\n');
    let parts: Vec<&str> = expected.split('…').collect();
    let last = parts.len() - 1;
    let pieces: Vec<&str> = parts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let p = if i > 0 { p.trim_start() } else { p };
            if i < last { p.trim_end() } else { p }
        })
        .collect();
    occurs(output, 0, &pieces, false)
}

/// Whether `line` matches `pattern`, in which `…` matches any text.
fn matches_line(line: &str, pattern: &str) -> bool {
    let pieces: Vec<&str> = pattern.split('…').collect();
    let Some(last) = pieces.last() else {
        return true;
    };
    occurs(line, 0, &pieces, true) && line.ends_with(last)
}

#[test]
fn examples_compile_as_documented() {
    let mut failures = Vec::new();
    let mut checked = 0;
    for doc in documents() {
        let blocks = blocks(&doc);
        let examples = examples(&blocks);
        let described: usize = examples
            .iter()
            .map(|e| e.outputs.len() + usize::from(e.diagnostics.is_some()))
            .sum();
        let descriptions = blocks
            .iter()
            .filter(|b| b.info == "ts output" || b.info == "text diagnostics")
            .count();
        if described != descriptions {
            failures.push(format!(
                "{}: a `ts output` or `text diagnostics` block comes before any example",
                doc.display()
            ));
        }
        for e in examples {
            checked += 1;
            let (src, before) = e.code.module();
            let out = compile(&src, &options());
            let actual: Vec<String> = out
                .diagnostics
                .iter()
                .map(|d| {
                    let (line, column) = line_column(&src, d.start);
                    let line = line - before;
                    format!("{line}:{}: effect{}: {}", column + 1, d.code, d.message)
                })
                .collect();
            let expected: Vec<&str> = e
                .diagnostics
                .map(|d| d.text.lines().filter(|l| !l.trim().is_empty()).collect())
                .unwrap_or_default();
            let same = actual.len() == expected.len()
                && actual
                    .iter()
                    .zip(&expected)
                    .all(|(a, p)| matches_line(a, p));
            if !same {
                failures.push(format!(
                    "{}: diagnostics differ\n  expected:\n    {}\n  actual:\n    {}",
                    e.code.place,
                    expected.join("\n    "),
                    actual.join("\n    ")
                ));
            }
            for o in &e.outputs {
                if !contains_fragment(&out.code, &o.text) {
                    failures.push(format!(
                        "{}: the output does not contain the fragment at {}\n--- fragment\n{}--- output\n{}",
                        e.code.place, o.place, o.text, out.code
                    ));
                }
            }
        }
    }
    assert!(checked > 20, "only {checked} examples found");
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
}

#[test]
fn fragments() {
    let out = "const a = $Effect.fn(\"a\")(function*() {\n  return 1\n})\nexport {}\n";
    assert!(contains_fragment(
        out,
        "const a = $Effect.fn(\"a\")(function*() { … })"
    ));
    assert!(contains_fragment(out, "  return 1  // the value\n})"));
    assert!(!contains_fragment(out, "return 2"));
    assert!(contains_fragment(out, "…\nexport {}"));
    assert!(matches_line(
        "1:5: effect1002: x is wrong",
        "1:5: effect1002: x …"
    ));
    assert!(!matches_line(
        "1:5: effect1002: x is wrong",
        "1:5: effect1002: x"
    ));
}

/// The sections of the specification's table: name, needed kinds of tests.
fn sections(spec: &str) -> Vec<(String, Vec<char>)> {
    let table = &spec[spec
        .find("### Sections")
        .expect("the specification lists its sections")..];
    table
        .lines()
        .filter(|l| l.starts_with("| [") || l.starts_with("| `"))
        .filter_map(|l| {
            let cells: Vec<&str> = l.split(" | ").collect();
            let name = cells.get(1)?.trim_matches('`').to_string();
            let needs = cells.get(2)?.trim_end_matches(" |").split(", ");
            Some((name, needs.filter_map(|k| k.chars().next()).collect()))
        })
        .collect()
}

/// The section names of the `// spec:` comments in `text`.
fn marks(text: &str) -> Vec<String> {
    text.lines()
        .filter_map(|l| l.trim_start().strip_prefix("// spec: "))
        .flat_map(|names| names.split(", ").map(|n| n.trim().to_string()))
        .collect()
}

#[test]
fn every_section_has_the_tests_it_needs() {
    let root = common::root();
    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
    let sections = sections(&read("docs/spec.md"));
    assert!(sections.len() > 15, "{} sections", sections.len());
    let mut runtime = String::new();
    for entry in std::fs::read_dir(root.join("tests")).unwrap().flatten() {
        let path = entry.path();
        if path.to_string_lossy().ends_with(".test.ts") {
            runtime.push_str(&std::fs::read_to_string(path).unwrap());
        }
    }
    let kinds = [
        ('R', marks(&runtime)),
        (
            'D',
            marks(&read("crates/effect_lang_compiler/tests/diagnostics.rs")),
        ),
        ('E', marks(&read("tests/type-errors/cases.effect"))),
    ];
    let mut failures = Vec::new();
    for (kind, names) in &kinds {
        for n in names {
            if !sections.iter().any(|(s, _)| s == n) {
                failures.push(format!("a {kind} test names `{n}`, which is not a section"));
            }
        }
    }
    for (name, needs) in &sections {
        for need in needs {
            let (_, names) = kinds.iter().find(|(k, _)| k == need).unwrap();
            if !names.contains(name) {
                failures.push(format!("section `{name}` has no {need} test"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// The skill names the version of the package that ships it, so that a release updates both.
#[test]
fn the_skill_names_the_version_of_its_package() {
    let root = common::root();
    let read = |p: &str| std::fs::read_to_string(root.join(p)).unwrap();
    let manifest = read("packages/core/package.json");
    let version = manifest
        .lines()
        .find_map(|l| l.trim().strip_prefix("\"version\": \""))
        .and_then(|rest| rest.split('"').next())
        .expect("packages/core/package.json has a version");
    let skill = read("packages/core/skills/effect-lang/SKILL.md");
    assert!(
        skill.contains(&format!("library_version: \"{version}\"")),
        "the frontmatter of the skill should say library_version: \"{version}\", the version of @effect-lang/core"
    );
}
