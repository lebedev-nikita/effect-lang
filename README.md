<img src="assets/icon.svg" width="64" height="64" alt="">

# Effect Lang

Effect Lang is a language that compiles to TypeScript with [Effect](https://effect.website) 4. It keeps TypeScript's
expressions, types and npm packages, and replaces the generators, `pipe` chains and class boilerplate of Effect code
with keywords.

```ts
service Users {
  fn find(id: string): User throws NotFound
}

fn greeting(id: string) {
  const user = try { Users.find(id)! } catch .NotFound {
    return "hello, stranger"
  }
  return `hello, ${user.name}`
}
```

TypeScript infers `greeting` as `(id: string) => Effect<string, never, Users>`.

Effect Lang is an unofficial prototype and a proposal to the Effect team. It is not affiliated with or endorsed by
Effect. Source files use the `.effect` extension to show what an official format could look like; the idea and the
extension are theirs to take.

## Status

The compiler, the TypeScript integration, the Vite plugin, the `effect-lang` command and the editor extensions work.
The packages are on npm under `@effect-lang`; the editor extensions are not published yet. Type checking relies on
content mappers from TypeScript 7.1, which is still a release candidate.

- [Language reference](docs/language.md): the syntax, with examples.
- [Specification](docs/spec.md): what each construct compiles to, which errors it gives, and the tests that pin it.
- [Architecture](docs/architecture.md): how the compiler and its tools fit together, and what is not done.

## Build

You need [Rust](https://rustup.rs), [Vite+](https://viteplus.dev) and [mise](https://mise.jdx.dev), which installs
the other pinned tools:

```sh
mise install
rustup target add wasm32-unknown-unknown wasm32-wasip2
just install
just test
```

`just` lists the other recipes: `emit` prints the TypeScript generated for a file, `fmt` formats the repository's
`.effect` files, `vscode` packages the VS Code extension, and `example` builds a library from `.effect` files.

## Use in a project

Install the packages and Effect; TypeScript 7.1 is `typescript@rc` until it is released:

```sh
bun add effect
bun add -d @effect-lang/core @effect-lang/vite-plugin typescript@rc
```

`@effect-lang/core` is the compiler, the `effect-lang` command and the content mapper; the Vite plugin is needed only to
build or test with Vite.

1. Type-check with TypeScript 7.1: add the content mapper to `tsconfig.json` and run `tsc --runExternalCode`.

   ```json
   "contentMappers": [{ "package": "@effect-lang/core", "extensions": [".effect"] }]
   ```

2. Compile with Vite+, Vite or Vitest: add the plugin to `vite.config.ts`. For `vp pack`, list it under `pack.plugins`
   as well.

   ```ts
   import effectLang from "@effect-lang/vite-plugin";

   export default defineConfig({ plugins: [effectLang()] });
   ```

3. Run: `effect-lang app.effect` runs a program the way `tsx` runs TypeScript: each `.effect` file is compiled in
   memory when it loads. It runs under the runtime that runs the command, Node 22.18 or later,
   Deno or Bun.

   ```sh
   effect-lang app.effect [arguments]               # without type checking
   effect-lang --check app.effect                   # tsc first, through the content mapper
   effect-lang watch app.effect                     # again after each change
   node --import @effect-lang/core/register app.ts  # a TypeScript entry point that imports .effect files
   ```

   Under Bun, stack traces show lines of the generated code, because Bun ignores the source maps of plugins
   ([oven-sh/bun#6173](https://github.com/oven-sh/bun/issues/6173)).

4. Edit: in VS Code, install the `.vsix` that `just vscode` builds, next to the TypeScript 7 extension. In Zed,
   install `editors/zed` as a dev extension. Both run the project's TypeScript 7 language server.

5. Format: `effect-lang fmt <files or directories>` formats `.effect` files in the style of Prettier. Both editor
   extensions format with the project's `@effect-lang/core`. To turn that off, set `effectLang.format.enable` to `false` in VS Code, or add
   `"language_servers": ["!effect-lang-format", "..."]` to the `Effect Lang` language settings in Zed.

   There is no configuration file of its own. `printWidth`, `tabWidth`, `useTabs`, `semi`, `singleQuote` and
   `trailingComma` come from the nearest Oxfmt or Prettier configuration, including Vite+'s `fmt` block and `overrides`
   for `*.effect`. An option the configuration does not set keeps its default: no semicolons, double quotes, trailing
   commas everywhere, and a width of 80 with Prettier or 100 otherwise.

6. Teach your coding agent: `@effect-lang/core`, which every package depends on, ships an Agent Skill for
   [TanStack Intent](https://tanstack.com/intent). `npx @tanstack/intent install` adds loading guidance to
   `AGENTS.md`, and `npx @tanstack/intent load @effect-lang/core#effect-lang` prints the skill. The skill teaches the
   language from scratch and bundles a script that compiles `.effect` files.
