# @effect-lang/vite-plugin

Compiles [Effect Lang](https://github.com/lebedev-nikita/effect-lang) modules in Vite 8, Vite+, Vitest and `vp pack`.

```sh
bun add -d @effect-lang/vite-plugin
bun add effect
```

```ts
import effectLang from "@effect-lang/vite-plugin";
import { defineConfig } from "vite";

export default defineConfig({ plugins: [effectLang()] });
```

TypeScript and test files import `.effect` modules with the extension: `import { greet } from "./greet.effect"`. A
compile error stops the build with its line and column. Under Vitest, the plugin keys the module cache with the
compiler, so a new compiler does not get output cached from an old one. With `vp pack`, list the plugin under
`pack.plugins` as well.

[Language reference](https://github.com/lebedev-nikita/effect-lang/blob/main/docs/language.md) · [Specification](https://github.com/lebedev-nikita/effect-lang/blob/main/docs/spec.md) · MIT
