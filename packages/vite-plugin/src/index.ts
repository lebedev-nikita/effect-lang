// Compiles `.effect` modules for Vite, Vite+ and Vitest.
import { createHash } from "node:crypto";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, relative, sep } from "node:path";

import { transformWithOxc, type Plugin } from "vite-plus";

interface Diagnostic {
  readonly message: string;
  readonly code: number;
  readonly line: number;
  readonly column: number;
}

interface CompileResult {
  readonly code: string;
  readonly map: string;
  readonly diagnostics: ReadonlyArray<Diagnostic>;
}

const require = createRequire(import.meta.url);
const wasm = require("@effect-lang/wasm") as {
  compile(source: string, fileName: string, keyBase: string): string;
};

/** Changes with the compiler, so that Vitest's module cache does not serve output of an older one. */
const compilerHash = createHash("sha256")
  .update(readFileSync(join(dirname(require.resolve("@effect-lang/wasm")), "effect_lang_wasm_bg.wasm")))
  .digest("hex")
  .slice(0, 16);

/** The module path that prefixes service keys and schema identifiers: `src/users`. */
const keyBase = (root: string, file: string): string =>
  relative(root, file).replace(/\.effect$/, "").split(sep).join("/");

export default function effectLang(): Plugin {
  let root = process.cwd();
  return {
    name: "effect-lang",
    enforce: "pre",
    configResolved(config) {
      root = config.root;
    },
    configureVitest(context) {
      context.defineCacheKeyGenerator(({ id }) =>
        id.split("?")[0]?.endsWith(".effect") ? `effect-lang-${compilerHash}` : undefined,
      );
    },
    async transform(source, id) {
      const file = id.split("?")[0] ?? id;
      if (!file.endsWith(".effect")) return null;
      const result = JSON.parse(wasm.compile(source, file, keyBase(root, file))) as CompileResult;
      const first = result.diagnostics[0];
      if (first !== undefined) {
        const more = result.diagnostics.length > 1 ? ` (and ${result.diagnostics.length - 1} more)` : "";
        this.error({
          message: `effect${first.code}: ${first.message}${more}`,
          id: file,
          loc: { file, line: first.line, column: first.column },
        });
      }
      const js = await transformWithOxc(result.code, `${file}.ts`, { lang: "ts", sourcemap: true }, JSON.parse(result.map));
      return js.map === undefined ? { code: js.code } : { code: js.code, map: js.map };
    },
  };
}
