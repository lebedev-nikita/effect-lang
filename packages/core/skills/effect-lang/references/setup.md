# Project setup

An Effect Lang project needs Effect 4, TypeScript 7.1 or later for type-checking, `@effect-lang/core`, and
`@effect-lang/vite-plugin` when it builds or tests with Vite.

| Package                    | Role                                                                                                  |
| -------------------------- | ----------------------------------------------------------------------------------------------------- |
| `effect` 4.2 or later      | The runtime the generated code imports.                                                               |
| `typescript` 7.1 or later  | Type-checks `.effect` files through a content mapper. Earlier versions cannot.                        |
| `@effect-lang/core`        | The compiler, the `effect-lang` command, and the content mapper that lets `tsc` read `.effect` files. |
| `@effect-lang/vite-plugin` | Compiles `.effect` modules for Vite, Vite+, Vitest and `vp pack`.                                     |

```sh
bun add effect
bun add -d @effect-lang/core @effect-lang/vite-plugin typescript@rc
```

`@effect-lang/core` is a direct dependency, so that the `effect-lang` command is installed.

TypeScript 7.1 is a release candidate for now, so it installs as `typescript@rc`.

## Type-checking

Add the content mapper to `tsconfig.json` and run `tsc` with `--runExternalCode`. The editor's TypeScript 7 language
server needs `runExternalCode` in its initialization options too.

```json
{
  "compilerOptions": {
    "module": "nodenext",
    "strict": true,
    "allowImportingTsExtensions": true,
    "noEmit": true
  },
  "include": ["src"],
  "contentMappers": [{ "package": "@effect-lang/core", "extensions": [".effect"] }]
}
```

TypeScript emits no JavaScript for mapped files: the JavaScript comes from the Vite plugin.

## Compiling and testing

Add the plugin to `vite.config.ts`; Vitest uses the same configuration. With `vp pack`, list it under `pack.plugins`
as well:

```text
import effectLang from "@effect-lang/vite-plugin"
import { defineConfig } from "vite-plus"

export default defineConfig({
  plugins: [effectLang()],
  pack: { plugins: [effectLang()] },
})
```

TypeScript and test files import `.effect` modules with the extension: `import { greet } from "./greet.effect"`.

## Running programs

`effect-lang` runs a `.effect` or TypeScript file the way `tsx` runs TypeScript: every `.effect` file is compiled in
memory when it loads. It does not type-check unless asked.

```sh
effect-lang scripts/seed.effect --dry-run             # arguments after the file go to the program
effect-lang --check src/server.effect                 # tsc for the nearest tsconfig.json first; stops on any error
effect-lang watch src/server.effect                   # runs again after a change
node --import @effect-lang/core/register src/main.ts  # Node's own flags, with a TypeScript entry point
```

The program runs under the runtime that runs the command: `node`, `deno run --allow-all` or `bun`. A compile error
stops it before anything runs, with the line and column. Node and Deno report runtime errors at `.effect` lines;
Bun reports lines of the generated code.

## Bun

`bun script.effect`, `bun app.ts` and `bun test` load `.effect` files through a preload in `bunfig.toml` at the
project's root; `bun test` reads only its own line:

```toml
preload = ["@effect-lang/core/register"]

[test]
preload = ["@effect-lang/core/register"]
```

Bun reads `bunfig.toml` from the current directory, so `cd /tmp && bun ~/app/script.effect` fails with a syntax error
from Bun itself, such as `Expected ";" but found "{"`. The command loads the compiler itself and runs from any
directory: `bun ~/app/node_modules/@effect-lang/core/dist/bin/effect-lang.js script.effect`, or
`bunx --bun effect-lang script.effect` inside the project.

A stack trace under Bun names the `.effect` file with the line and column of the generated code, because Bun ignores
the source maps of plugins ([oven-sh/bun#6173](https://github.com/oven-sh/bun/issues/6173)). `effect-lang emit` prints
that code with the same lines.

## The loader's cache

`effect-lang` and `@effect-lang/core/register` keep what they compile in `node_modules/.cache/effect-lang` of the
nearest directory above the file that has a `node_modules`, so a later run loads no compiler. An entry is used only
while the file's text and path, its nearest `package.json` and the compiler are the same; otherwise the file is
compiled again. Deleting the directory is always safe. `EFFECT_LANG_DISABLE_CACHE=1` turns the cache off; without a
writable `node_modules`, every run compiles.

## Building a library

A library builds its JavaScript with `vp pack` and its declarations with `tsc`. For `tsc` to name the declarations
`greet.d.ts` and rewrite imports to `./greet.js`, set `outputExtensions` on the content mapper:

```json
{
  "compilerOptions": {
    "declaration": true,
    "emitDeclarationOnly": true,
    "rewriteRelativeImportExtensions": true,
    "rootDir": "src",
    "outDir": "dist"
  },
  "contentMappers": [
    {
      "package": "@effect-lang/core",
      "extensions": [".effect"],
      "outputExtensions": { ".effect": ".js" }
    }
  ]
}
```

## Formatting

`effect-lang fmt <files or directories>` formats `.effect` files in the style of Prettier, with the options of the
project's Oxfmt or Prettier configuration. `effect-lang fmt --stdin-filepath <file>` formats standard input for an
editor. The VS Code and Zed extensions format with the project's `@effect-lang/core`, with the same options.

## When tooling fails

- **`tsc` reports nothing for `.effect` files, or cannot find their modules**: the `contentMappers` entry or
  `--runExternalCode` is missing, or TypeScript is older than 7.1.
- **Vite or Vitest cannot load a `.effect` import**: the plugin is missing from the configuration that runs.
- **The plugin stops the build with `effect1001` to `effect1006`**: the file has a compile error; the message gives the
  line and column.
- **Bun reports a syntax error in a `.effect` file that the compiler accepts**: Bun did not load the preload; see
  [Bun](#bun).
