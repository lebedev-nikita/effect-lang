# Effect Lang

A language that compiles to TypeScript with Effect 4. Read `docs/language.md` for the language and
`docs/architecture.md` before changing the compiler or its tools. `just` lists the recipes; `just test` runs
everything that CI runs except `just check`.

- All language logic lives in `crates/effect_lang_compiler`. The npm packages and editor extensions only adapt it; keep them
  thin.
- A change to the language changes `docs/language.md` and the agent skill in `packages/core/skills/effect-lang` in the
  same commit. The skill's `effect` code blocks must compile without diagnostics; `cargo test` checks them.
- Every construct needs a fixture in `tests/fixtures` that type-checks through the content mapper and runs in
  `tests/*.test.ts`. Deliberate type errors go in `tests/type-errors` with their expected line and column.
- After changing `crates/`, run `just wasm`: the content mapper and the Vite plugin load the compiler from
  `packages/core/dist`.
- After changing `editors/tree-sitter-effect/grammar.js`, run `just grammar` and commit the generated `src/`. Then update
  `rev` in `editors/zed/extension.toml` to a commit that contains the new grammar.

# Learning more about Effect

This repository uses the Effect Typescript library.

Before writing any Effect code, first read `node_modules/effect/AGENTS.md`
**completely**, and follow the links in the file when required.

If you need to learn more about particular Effect apis and concepts that the
guide doesn't cover, search through the source code in `node_modules/effect/src`.
