# Effect Lang

A language that compiles to TypeScript with Effect 4. Read `docs/language.md` for the language, `docs/spec.md` for
what each construct compiles to and which errors it gives, and `docs/architecture.md` before changing the compiler or
its tools. `just` lists the recipes; `just test` runs
everything that CI runs except `just check`.

- All language logic lives in `crates/effect_lang_compiler`. The npm packages and editor extensions only adapt it; keep them
  thin.
- A change to the language changes `docs/spec.md`, `docs/language.md` and the agent skill in
  `packages/core/skills/effect-lang` in the same commit. Their examples are tests: `cargo test` compiles them and
  compares the output fragments and diagnostics written next to them, as the specification's "Reading the examples"
  describes. No command rewrites them.
- Every construct needs a fixture in `tests/fixtures` that type-checks through the content mapper and runs in
  `tests/*.test.ts`. Deliberate type errors go in `tests/type-errors/cases.effect`, each marked
  `// error TS2322 at 9` on its line. Every test names the sections of the specification it pins in a
  `// spec: name` comment; `cargo test` fails when a section lacks a kind of test it needs.
- After changing `crates/`, run `just wasm`: the content mapper and the Vite plugin load the compiler from
  `packages/core/wasm`. The packages' own TypeScript runs from their `dist/`; `just packages` builds it, and the
  recipes that use it build it first.
- The two npm packages and the crates share one version, the compiler's: change it in `packages/*/package.json` and
  `Cargo.toml` together. The editor extensions keep versions of their own, because they are released separately and
  run the `@effect-lang/core` of the project they open. `just publish` releases the npm packages from `main` after
  every check, including `just pack-test`, which installs the packed packages into `tests/consumer`. Release notes
  live in GitHub Releases, not in a changelog file: after publishing, write them for users with
  `gh release create v<version>`.
- After changing `editors/tree-sitter-effect/grammar.js`, run `just grammar` and commit the generated `src/`. Then update
  `rev` in `editors/zed/extension.toml` to a commit that contains the new grammar.

# Learning more about Effect

This repository uses the Effect Typescript library.

Before writing any Effect code, first read `node_modules/effect/AGENTS.md`
**completely**, and follow the links in the file when required.

If you need to learn more about particular Effect apis and concepts that the
guide doesn't cover, search through the source code in `node_modules/effect/src`.
