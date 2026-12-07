// Parses the Effect Lang examples of the documentation with this grammar, and fails on any error
// node. The blocks are marked as `crates/effect_lang_compiler/tests/common/mod.rs` describes; an
// example followed by a `text diagnostics` block is wrong on purpose and is skipped.
import { spawnSync } from "node:child_process";
import { mkdtempSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join, relative } from "node:path";

const grammar = join(import.meta.dirname, "..");
const root = join(grammar, "../..");
const skill = join(root, "packages/core/skills/effect-lang");
const documents = [
  join(root, "docs/spec.md"),
  join(root, "docs/language.md"),
  join(skill, "SKILL.md"),
  ...readdirSync(join(skill, "references"))
    .sort()
    .map((f) => join(skill, "references", f)),
];

interface Block {
  readonly info: string;
  readonly place: string;
  readonly text: string;
}

const blocks = (doc: string): Block[] => {
  const out: Block[] = [];
  let open: { info: string; start: number; body: string[] } | undefined;
  readFileSync(doc, "utf8")
    .split("\n")
    .forEach((line, i) => {
      if (open === undefined) {
        if (line.startsWith("```")) open = { info: line.slice(3).trim(), start: i + 1, body: [] };
      } else if (line.trim() === "```") {
        out.push({
          info: open.info,
          place: `${relative(root, doc)}:${open.start}`,
          text: open.body.join("\n"),
        });
        open = undefined;
      } else {
        open.body.push(line);
      }
    });
  return out;
};

const isExample = (b: Block): boolean => ["effect", "ts effect", "ts effect body"].includes(b.info);

const dir = mkdtempSync(join(tmpdir(), "effect-examples-"));
const failures: string[] = [];
let parsed = 0;
for (const doc of documents) {
  const all = blocks(doc);
  all.forEach((block, i) => {
    if (!isExample(block)) return;
    const next = all.slice(i + 1).find((b) => isExample(b) || b.info === "text diagnostics");
    if (next?.info === "text diagnostics") return;
    const file = join(dir, `${parsed++}.effect`);
    writeFileSync(file, `${block.text}\n`);
    const result = spawnSync(join(grammar, "node_modules/.bin/tree-sitter"), ["parse", file], {
      cwd: grammar,
      encoding: "utf8",
    });
    if (/ERROR|MISSING/.test(result.stdout) || result.status === null) {
      failures.push(`${block.place}: parse errors\n${block.text}`);
    }
  });
}
if (failures.length > 0) {
  console.error(failures.join("\n\n"));
  process.exit(1);
}
console.log(`parsed ${parsed} examples of the documentation`);
