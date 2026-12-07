#!/usr/bin/env node
// Compiles .effect files with the Effect Lang compiler and prints their diagnostics, one per line, to stderr.
// Usage: node compile.cjs <file.effect>... [--code]
//   --code  also prints the generated TypeScript of each file to stdout.
// Exit codes: 0 no diagnostics, 1 diagnostics, 2 bad usage or the compiler was not found.
"use strict";

const fs = require("node:fs");
const path = require("node:path");
const { createRequire } = require("node:module");

const args = process.argv.slice(2);
const code = args.includes("--code");
const files = args.filter((a) => a !== "--code");
if (files.length === 0 || files.some((f) => f.startsWith("--"))) {
  console.error("Usage: node compile.cjs <file.effect>... [--code]");
  process.exit(2);
}

/** The compiler: from the package that ships this skill, or as the project or its adapters resolve it. */
function loadCompiler() {
  const fromProject = createRequire(path.join(process.cwd(), "package.json"));
  const attempts = [
    () => require(path.join(__dirname, "..", "..", "..")),
    () => fromProject("@effect-lang/wasm"),
    () => createRequire(fromProject.resolve("@effect-lang/content-mapper/package.json"))("@effect-lang/wasm"),
  ];
  for (const attempt of attempts) {
    try {
      const compiler = attempt();
      if (typeof compiler.compile === "function") return compiler;
    } catch {
      // Try the next location.
    }
  }
  console.error(
    "Cannot find the Effect Lang compiler (@effect-lang/wasm). Install @effect-lang/content-mapper or " +
      "@effect-lang/vite-plugin in the project, or run this script from the project root.",
  );
  process.exit(2);
}

const compiler = loadCompiler();
let failed = false;
for (const file of files) {
  let source;
  try {
    source = fs.readFileSync(file, "utf8");
  } catch (error) {
    console.error(`${file}: cannot read: ${error.message}`);
    process.exit(2);
  }
  const result = JSON.parse(compiler.compile(source, file, ""));
  for (const d of result.diagnostics) {
    console.error(`${file}:${d.line}:${d.column + 1}: effect${d.code}: ${d.message}`);
    failed = true;
  }
  if (code) {
    if (files.length > 1) console.log(`// ${file}`);
    console.log(result.code);
  }
}
process.exitCode = failed ? 1 : 0;
