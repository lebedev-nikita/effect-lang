// Compiles `.effect` modules for Vite, Vite+ and Vitest.
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";

import { transformWithOxc, type Plugin } from "vite";

const require = createRequire(import.meta.url);
const core = require("@effect-lang/core") as typeof import("@effect-lang/core");

/** Changes with the compiler, so that Vitest's module cache does not serve output of an older one. */
const compilerHash = createHash("sha256")
  .update(
    readFileSync(join(dirname(require.resolve("@effect-lang/core")), "effect_lang_wasm_bg.wasm")),
  )
  .digest("hex")
  .slice(0, 16);

/** The part of the context of Vitest's `configureVitest` hook that the plugin uses. */
interface VitestContext {
  defineCacheKeyGenerator(key: (spec: { id: string }) => string | undefined): void;
}

/** A Vite plugin that also tells Vitest when its compiled modules are stale. */
export type EffectLangPlugin = Plugin & { configureVitest(context: VitestContext): void };

export default function effectLang(): EffectLangPlugin {
  return {
    name: "effect-lang",
    enforce: "pre",
    configureVitest(context) {
      context.defineCacheKeyGenerator(({ id }) =>
        id.split("?")[0]?.endsWith(".effect") ? `effect-lang-${compilerHash}` : undefined,
      );
    },
    async transform(source, id) {
      const file = id.split("?")[0] ?? id;
      if (!file.endsWith(".effect")) return null;
      const result = core.compile(source, file);
      const first = result.diagnostics[0];
      if (first !== undefined) {
        const more =
          result.diagnostics.length > 1 ? ` (and ${result.diagnostics.length - 1} more)` : "";
        this.error({
          message: `effect${first.code}: ${first.message}${more}`,
          id: file,
          loc: { file, line: first.line, column: first.column },
        });
      }
      const js = await transformWithOxc(
        result.code,
        `${file}.ts`,
        { lang: "ts", sourcemap: true },
        JSON.parse(result.map),
      );
      return js.map === undefined ? { code: js.code } : { code: js.code, map: js.map };
    },
  };
}
