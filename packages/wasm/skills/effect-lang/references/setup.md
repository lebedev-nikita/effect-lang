# Project setup

An Effect Lang project needs TypeScript 7.1 or later for type-checking, Effect 4, and the two adapter packages. Both
adapters run the compiler from `@effect-lang/wasm`.

| Package | Role |
|---|---|
| `effect` 4.2 or later | The runtime the generated code imports. |
| `typescript` 7.1 or later | Type-checks `.effect` files through a content mapper. Earlier versions cannot. |
| `@effect-lang/content-mapper` | Lets `tsc` and the TypeScript language server read `.effect` files. |
| `@effect-lang/vite-plugin` | Compiles `.effect` modules for Vite, Vite+, Vitest and `vp pack`. |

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
  "contentMappers": [{ "package": "@effect-lang/content-mapper", "extensions": [".effect"] }]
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
      "package": "@effect-lang/content-mapper",
      "extensions": [".effect"],
      "outputExtensions": { ".effect": ".js" }
    }
  ]
}
```

## Formatting

`effect-lang fmt <files or directories>` formats `.effect` files in the style of Prettier, with the options of the
project's Oxfmt or Prettier configuration. `effect-lang fmt --stdin-filepath <file>` formats standard input for an
editor. The CLI is built from the Effect Lang repository with `cargo install --path crates/effect_lang_cli`. The VS
Code and Zed extensions format with the compiler of the project's `@effect-lang/content-mapper`, with the same options.

## When tooling fails

- **`tsc` reports nothing for `.effect` files, or cannot find their modules**: the `contentMappers` entry or
  `--runExternalCode` is missing, or TypeScript is older than 7.1.
- **Vite or Vitest cannot load a `.effect` import**: the plugin is missing from the configuration that runs.
- **The plugin stops the build with `effect1001` to `effect1006`**: the file has a compile error; the message gives the
  line and column.
