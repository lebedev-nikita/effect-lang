// The compiler of @effect-lang/core, for the loaders and the commands.
import { existsSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join } from "node:path";

export const core = createRequire(import.meta.url)(
  "@effect-lang/core",
) as typeof import("@effect-lang/core");

/** A file the compiler rejects. The message has a line for each diagnostic. */
export class CompileError extends Error {
  override readonly name = "CompileError";
}

/**
 * The TypeScript a runtime loads for the file at the absolute path `file`, with its source map
 * inline. Throws a `CompileError` when the compiler rejects the file.
 */
export const load = (file: string): string => {
  const out = core.compile(readFileSync(file, "utf8"), file);
  if (out.diagnostics.length > 0) {
    throw new CompileError(out.diagnostics.map((d) => d.text).join("\n"));
  }
  const map = Buffer.from(out.map).toString("base64");
  return `${out.code}\n//# sourceMappingURL=data:application/json;base64,${map}\n`;
};

/** The directory of the nearest `package.json` above `file`, or the file's directory. */
export const packageRoot = (file: string): string => {
  for (let dir = dirname(file); ; dir = dirname(dir)) {
    if (existsSync(join(dir, "package.json"))) return dir;
    if (dirname(dir) === dir) return dirname(file);
  }
};
