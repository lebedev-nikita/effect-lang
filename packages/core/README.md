# @effect-lang/core

The [Effect Lang](https://github.com/lebedev-nikita/effect-lang) compiler, built to WebAssembly. Effect Lang is a
language that compiles to TypeScript with [Effect](https://effect.website) 4. The other packages run this one; a
project installs it through them.

```ts
import { compile, format } from "@effect-lang/core";

const { code, map, diagnostics } = compile(source, "/abs/path/src/users.effect");
const formatted = format(source, "/abs/path/src/users.effect").code;
```

- `compile(source, path, spans?)` gives the generated TypeScript, a source map, and the diagnostics, each with the
  line, the column and the printed form `file:line:column: effectN: message`.
- `format(source, path)` formats with the options of the nearest Prettier or Oxfmt configuration.
- `handle` and `handleFormat` answer the messages of TypeScript's content mapper protocol and of a language server
  that formats.

Paths are absolute. The module reads the `package.json` and configuration files it needs through Node's `fs`.

## Agent skill

The package ships a skill that teaches coding agents the language, for [TanStack Intent](https://tanstack.com/intent):
`npx @tanstack/intent load @effect-lang/core#effect-lang` prints it.

[Language reference](https://github.com/lebedev-nikita/effect-lang/blob/main/docs/language.md) · [Specification](https://github.com/lebedev-nikita/effect-lang/blob/main/docs/spec.md) · MIT
