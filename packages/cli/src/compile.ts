// Compiles .effect files with the WebAssembly compiler, for the loaders and the commands.
import { existsSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, relative, sep } from "node:path";

export interface Diagnostic {
  readonly message: string;
  readonly code: number;
  /** 1-based. */
  readonly line: number;
  /** 0-based, in UTF-16 code units. */
  readonly column: number;
}

export interface Compiled {
  readonly code: string;
  readonly map: string;
  readonly diagnostics: ReadonlyArray<Diagnostic>;
}

export interface Formatted {
  readonly code?: string;
  readonly diagnostics?: ReadonlyArray<Diagnostic>;
  readonly problems: ReadonlyArray<string>;
}

const wasm = createRequire(import.meta.url)("@effect-lang/wasm") as {
  compile(source: string, fileName: string, keyBase: string): string;
  format(source: string, path: string, readFile: (path: string) => string | undefined): string;
};

/** A file the compiler rejects. The message has a line for each diagnostic. */
export class CompileError extends Error {
  override readonly name = "CompileError";
}

/** `file:line:column: effectN: message`, with a 1-based column. */
export const describe = (file: string, d: Diagnostic): string =>
  `${file}:${d.line}:${d.column + 1}: effect${d.code}: ${d.message}`;

/** The directory of the nearest `package.json` above `file`, or the file's directory. */
export const packageRoot = (file: string): string => {
  for (let dir = dirname(file); ; dir = dirname(dir)) {
    if (existsSync(join(dir, "package.json"))) return dir;
    if (dirname(dir) === dir) return dirname(file);
  }
};

/** The module path that prefixes service keys and schema identifiers: `src/users`. */
const keyBase = (file: string): string =>
  relative(packageRoot(file), file)
    .replace(/\.effect$/, "")
    .split(sep)
    .join("/");

/** Compiles the file at the absolute path `file`. */
export const compile = (file: string, source = readFileSync(file, "utf8")): Compiled =>
  JSON.parse(wasm.compile(source, file, keyBase(file))) as Compiled;

/**
 * The TypeScript a runtime loads for the file at the absolute path `file`, with its source map
 * inline. Throws a `CompileError` when the compiler rejects the file.
 */
export const load = (file: string): string => {
  const out = compile(file);
  if (out.diagnostics.length > 0) {
    throw new CompileError(out.diagnostics.map((d) => describe(file, d)).join("\n"));
  }
  const map = Buffer.from(out.map).toString("base64");
  return `${out.code}\n//# sourceMappingURL=data:application/json;base64,${map}\n`;
};

/** Formats `source` as the file at the absolute path `file`, with the options of its project. */
export const format = (
  source: string,
  file: string,
  readFile: (path: string) => string | undefined,
): Formatted => JSON.parse(wasm.format(source, file, readFile)) as Formatted;
