// The compiler of @effect-lang/core, for the loaders and the commands.
import { createRequire } from "node:module";

import * as builtin from "./builtins.ts";
import * as cache from "./cache.ts";

type Core = typeof import("@effect-lang/core");

let core: Core | undefined;

/**
 * The compiler. Loading it instantiates its WebAssembly, so the loader does that only on its
 * first cache miss, and a program whose `.effect` files are all cached never does.
 */
export const compiler = (): Core =>
  (core ??= createRequire(import.meta.url)("@effect-lang/core") as Core);

/** A file the compiler rejects. The message has a line for each diagnostic. */
export class CompileError extends Error {
  override readonly name = "CompileError";
}

/**
 * The TypeScript a runtime loads for the file at the absolute path `file`, with its source map
 * inline. Throws a `CompileError` when the compiler rejects the file. The output comes from the
 * disk cache when it has the file.
 */
export const load = (file: string): string => {
  const source = builtin.fs().readFileSync(file, "utf8");
  const slot = cache.slot(file, source);
  let out = slot === undefined ? undefined : cache.read(slot);
  if (out === undefined) {
    const compiled = compiler().compile(source, file);
    if (compiled.diagnostics.length > 0) {
      throw new CompileError(compiled.diagnostics.map((d) => d.text).join("\n"));
    }
    if (slot !== undefined) cache.write(slot, compiled);
    out = compiled;
  }
  const map = Buffer.from(out.map).toString("base64");
  return `${out.code}\n//# sourceMappingURL=data:application/json;base64,${map}\n`;
};

/** The directory of the nearest `package.json` above `file`, or the file's directory. */
export const packageRoot = (file: string): string => {
  const { existsSync } = builtin.fs();
  const { dirname, join } = builtin.path();
  for (let dir = dirname(file); ; dir = dirname(dir)) {
    if (existsSync(join(dir, "package.json"))) return dir;
    if (dirname(dir) === dir) return dirname(file);
  }
};
