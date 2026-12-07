// The loader's disk cache: the compiler's output for each .effect file, in
// node_modules/.cache/effect-lang of the nearest directory above the file that has a node_modules,
// so that a later process can run the file without loading the compiler.
import { createRequire } from "node:module";

import type { Compiled } from "@effect-lang/core";

import * as builtin from "./builtins.ts";

/** What the cache keeps of the compiler's output: the code and its source map, apart. */
export type Output = Pick<Compiled, "code" | "map">;

/**
 * Everything the output depends on. `compile` reads the source, the path, and the nearest
 * `package.json`, whose `name` starts the file's service keys.
 */
export interface Key {
  /** The layout of an entry; changing it makes every entry a miss. */
  readonly format: 1;
  /** The compiler's version, and the size, times and inode of its WebAssembly. */
  readonly compiler: string;
  readonly path: string;
  readonly source: string;
  /** The path and the text of the nearest `package.json`, or `null` when there is none. */
  readonly manifest: string | null;
  readonly manifestText: string | null;
}

/** The place of one file in the cache. */
export interface Slot {
  readonly key: Key;
  /** The file of the entry: the key's fields, `code` and `map`, as JSON. */
  readonly file: string;
}

/** The variable that turns the cache off, when it is set to anything but ``, `0` or `false`. */
export const DISABLE = "EFFECT_LANG_DISABLE_CACHE";

/**
 * The slot of the file at the absolute path `path` whose text is `source`, or `undefined` when
 * the cache is off or no directory above the file has a `node_modules`.
 */
export const slot = (path: string, source: string): Slot | undefined => {
  const off = process.env[DISABLE];
  if (off !== undefined && !["", "0", "false"].includes(off)) return undefined;
  const project = projectOf(path);
  if (project === undefined) return undefined;
  const { basename, join, relative } = builtin.path();
  const manifest = manifestOf(path);
  const key: Key = {
    format: 1,
    compiler: compilerIdentity(),
    path,
    source,
    manifest: manifest?.path ?? null,
    manifestText: manifest?.text ?? null,
  };
  // A file has one entry, which a new key replaces, so the directory grows only with the files
  // the project loads. The name starts with the file's name, for people who look; the hash of
  // its path in the project tells apart files with the same name.
  const name = `${basename(path).slice(0, 64)}-${hash(relative(project, path))}.json`;
  return { key, file: join(project, "node_modules", ".cache", "effect-lang", name) };
};

/**
 * The output stored for the slot's key, or `undefined` when the entry is missing, unreadable or
 * stale.
 */
export const read = (slot: Slot): Output | undefined => {
  let entry: Record<string, unknown>;
  try {
    entry = JSON.parse(builtin.fs().readFileSync(slot.file, "utf8")) as Record<string, unknown>;
  } catch {
    return undefined;
  }
  if (typeof entry !== "object" || entry === null) return undefined;
  for (const [field, value] of Object.entries(slot.key)) {
    if (entry[field] !== value) return undefined;
  }
  const { code, map } = entry;
  return typeof code === "string" && typeof map === "string" ? { code, map } : undefined;
};

/**
 * Stores the output for the slot's key. Other processes may read the entry meanwhile, so the
 * text goes to a file of its own, which then replaces the entry. Stores nothing when the nearest
 * `package.json` changed after the key was taken, since the compiler may have read the new one,
 * or when the directory cannot be written.
 */
export const write = (slot: Slot, output: Output): void => {
  if ((manifestOf(slot.key.path)?.text ?? null) !== slot.key.manifestText) return;
  const { mkdirSync, renameSync, rmSync, writeFileSync } = builtin.fs();
  const temporary = `${slot.file}.${process.pid}.${Math.random().toString(36).slice(2)}.tmp`;
  try {
    mkdirSync(builtin.path().dirname(slot.file), { recursive: true });
    const entry = { ...slot.key, code: output.code, map: output.map };
    writeFileSync(temporary, JSON.stringify(entry), { flag: "wx" });
    renameSync(temporary, slot.file);
  } catch {
    try {
      rmSync(temporary, { force: true });
    } catch {
      // Even with `force`, it throws when a parent is not a directory.
    }
  }
};

/** The project of each directory looked at: the nearest directory with a `node_modules`. */
const projects = new Map<string, string | undefined>();

const projectOf = (path: string): string | undefined => {
  const { dirname, join } = builtin.path();
  const visited: string[] = [];
  let project: string | undefined;
  for (let dir = dirname(path); ; dir = dirname(dir)) {
    if (projects.has(dir)) {
      project = projects.get(dir);
      break;
    }
    visited.push(dir);
    if (
      builtin.fs().statSync(join(dir, "node_modules"), { throwIfNoEntry: false })?.isDirectory()
    ) {
      project = dir;
      break;
    }
    if (dirname(dir) === dir) break;
  }
  for (const dir of visited) projects.set(dir, project);
  return project;
};

/** The nearest `package.json` above `path` that can be read: the one `compile` reads. */
const manifestOf = (path: string): { path: string; text: string } | undefined => {
  const { readFileSync } = builtin.fs();
  const { dirname, join } = builtin.path();
  for (let dir = dirname(path); ; dir = dirname(dir)) {
    const manifest = join(dir, "package.json");
    try {
      return { path: manifest, text: readFileSync(manifest, "utf8") };
    } catch {
      if (dirname(dir) === dir) return undefined;
    }
  }
};

let identity: string | undefined;

/**
 * Tells compilers apart without reading the WebAssembly, which would take longer than the rest
 * of a cached load. A release changes the version; a build or an install writes the file, which
 * changes its change time and usually its inode, even when the package manager keeps the
 * modification time of the tarball. Times are truncated as Deno gives them: modification times
 * to milliseconds, change times to seconds.
 */
const compilerIdentity = (): string => {
  if (identity !== undefined) return identity;
  const { readFileSync, statSync } = builtin.fs();
  const { dirname, join } = builtin.path();
  const wasm = dirname(createRequire(import.meta.url).resolve("@effect-lang/core"));
  const { size, mtimeMs, ctimeMs, ino } = statSync(join(wasm, "effect_lang_wasm_bg.wasm"));
  const manifest = readFileSync(join(wasm, "..", "package.json"), "utf8");
  const { version } = JSON.parse(manifest) as { version: string };
  const times = `${Math.trunc(mtimeMs)} ${Math.trunc(ctimeMs / 1000)}`;
  identity = `${version} ${size} ${times} ${ino}`;
  return identity;
};

/** A 53-bit hash of `text` in base 36 (cyrb53). */
const hash = (text: string): string => {
  let h1 = 0xdeadbeef;
  let h2 = 0x41c6ce57;
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i);
    h1 = Math.imul(h1 ^ c, 2654435761);
    h2 = Math.imul(h2 ^ c, 1597334677);
  }
  h1 = Math.imul(h1 ^ (h1 >>> 16), 2246822507) ^ Math.imul(h2 ^ (h2 >>> 13), 3266489909);
  h2 = Math.imul(h2 ^ (h2 >>> 16), 2246822507) ^ Math.imul(h1 ^ (h1 >>> 13), 3266489909);
  return (4294967296 * (2097151 & h2) + (h1 >>> 0)).toString(36);
};
