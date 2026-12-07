// The commands of `effect-lang`. Running a file works like tsx: the file and every .effect file it
// imports are compiled in memory, in the runtime that runs this command.
import { spawn, spawnSync } from "node:child_process";
import {
  existsSync,
  readdirSync,
  readFileSync,
  statSync,
  watch as fsWatch,
  writeFileSync,
} from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve, sep } from "node:path";
import { pathToFileURL } from "node:url";

import type { Diagnostic } from "@effect-lang/core";

import { CompileError, compiler, packageRoot } from "./compile.ts";

const USAGE = `Usage:
  effect-lang [--check] <file> [arguments...]        Run a .effect or TypeScript file. --check first type-checks
                                                     the project of its nearest tsconfig.json with tsc.
  effect-lang watch [--check] <file> [arguments...]  Run a file, and again whenever a file it loaded changes.
  effect-lang fmt [--check] <paths...>               Format .effect files, or the .effect files in directories,
                                                     in place. --check only lists the files that would change.
  effect-lang fmt --stdin-filepath <path>            Format standard input as the file at <path> and print it.
  effect-lang emit <files...> [--map]                Print the TypeScript generated for .effect files, and their
                                                     diagnostics on stderr. --map also prints the span map.

fmt takes its options from the nearest Prettier or Oxfmt configuration.`;

/** Runs a command. Returns the exit code, or `undefined` when a program runs on. */
export const main = async (args: ReadonlyArray<string>): Promise<number | undefined> => {
  const [command, ...rest] = args;
  switch (command) {
    case undefined:
      return usage(2);
    case "-h":
    case "--help":
      return usage(0);
    case "fmt":
      return fmt(rest);
    case "emit":
      return emit(rest);
    case "watch":
      return watch(rest);
    default:
      return run(args);
  }
};

const usage = (code: number): number => {
  (code === 0 ? console.log : console.error)(USAGE);
  return code;
};

const runtime = (): "bun" | "deno" | "node" =>
  process.versions["bun"] !== undefined
    ? "bun"
    : process.versions["deno"] !== undefined
      ? "deno"
      : "node";

const run = async (args: ReadonlyArray<string>): Promise<number | undefined> => {
  const check = args[0] === "--check";
  const [file, ...rest] = check ? args.slice(1) : args;
  if (file === undefined || file.startsWith("-")) return usage(2);
  const path = resolve(file);
  if (check) {
    const status = typecheck(path);
    if (status !== 0) return status;
  }
  await import("./register.ts");
  // The program sees its arguments where it would if the runtime had started it.
  process.argv = [...process.argv.slice(0, 1), path, ...rest];
  try {
    await import(pathToFileURL(path).href);
  } catch (e) {
    const diagnostics = compileErrorMessage(e);
    if (diagnostics === undefined) throw e;
    console.error(diagnostics);
    return 1;
  }
  return undefined;
};

/** The diagnostics of a `CompileError`, which Deno passes on as a `TypeError` with its text. */
const compileErrorMessage = (e: unknown): string | undefined => {
  if (e instanceof CompileError) return e.message;
  const prefix = "CompileError: ";
  return e instanceof TypeError && e.message.startsWith(prefix)
    ? e.message.slice(prefix.length)
    : undefined;
};

/**
 * Type-checks the project of the nearest `tsconfig.json` above `file` with the project's `tsc`
 * and the content mapper. Returns tsc's exit code.
 */
const typecheck = (file: string): number => {
  let config: string | undefined;
  for (let dir = dirname(file); config === undefined; dir = dirname(dir)) {
    if (existsSync(join(dir, "tsconfig.json"))) config = join(dir, "tsconfig.json");
    else if (dirname(dir) === dir) break;
  }
  if (config === undefined) {
    console.error(`effect-lang: --check needs a tsconfig.json in a directory above ${file}`);
    return 2;
  }
  let tsc: string;
  try {
    const manifest = createRequire(config).resolve("typescript/package.json");
    const bin = (JSON.parse(readFileSync(manifest, "utf8")) as { bin?: { tsc?: string } }).bin;
    tsc = join(dirname(manifest), bin?.tsc ?? "bin/tsc");
  } catch {
    console.error(
      `effect-lang: --check needs the typescript package where ${config} can import it`,
    );
    return 2;
  }
  // The content mapper runs on Node, so tsc does as well.
  const node = runtime() === "node" ? process.execPath : "node";
  const result = spawnSync(node, [tsc, "-p", config, "--noEmit", "--runExternalCode"], {
    stdio: "inherit",
  });
  return result.status ?? 1;
};

/** Source files whose change restarts a program under Bun and Deno. */
const SOURCE = /\.(effect|[cm]?[jt]sx?|json)$/;

/** Runs this command without `watch` in a child process, and again after a change. */
const watch = async (args: ReadonlyArray<string>): Promise<number> => {
  const file = args.find((a) => !a.startsWith("-"));
  if (file === undefined) return usage(2);
  // The file this command runs from, which may be the source or the build.
  const bin = process.argv[1] ?? "";
  if (runtime() === "node") {
    // Node watches every file the program loads, the .effect files included.
    const child = spawn(process.execPath, ["--watch", bin, ...args], { stdio: "inherit" });
    return new Promise((done) => child.on("exit", (code) => done(code ?? 1)));
  }
  // Bun and Deno do not watch the files a plugin or a hook loads, so this watches the source
  // files of the program's package instead.
  const command = runtime() === "deno" ? ["run", "--allow-all", bin, ...args] : [bin, ...args];
  const start = () => spawn(process.execPath, command, { stdio: "inherit" });
  let child = start();
  let running = true;
  child.on("exit", () => (running = false));
  let timer: ReturnType<typeof setTimeout> | undefined;
  const restart = (changed: string) => {
    console.error(`effect-lang: ${changed} changed, restarting`);
    const next = () => {
      child = start();
      running = true;
      child.on("exit", () => (running = false));
    };
    if (!running) return next();
    child.once("exit", next);
    child.kill();
  };
  const root = packageRoot(resolve(file));
  fsWatch(root, { recursive: true }, (_, name) => {
    if (name === null || !SOURCE.test(name)) return;
    if (name.split(sep).some((part) => part === "node_modules" || part.startsWith("."))) return;
    clearTimeout(timer);
    timer = setTimeout(() => restart(name), 100);
  });
  return new Promise(() => {});
};

const emit = (args: ReadonlyArray<string>): number => {
  const map = args.includes("--map");
  const files = args.filter((a) => a !== "--map");
  if (files.length === 0 || files.some((f) => f.startsWith("-"))) return usage(2);
  let status = 0;
  for (const file of files) {
    const source = readSource(file);
    if (source === undefined) {
      status = 1;
      continue;
    }
    const out = compiler().compile(source, resolve(file), map);
    if (files.length > 1) console.log(`// ${file}`);
    process.stdout.write(out.code);
    for (const s of out.spans ?? []) {
      const [generated, generatedLength] = s.generated;
      const [start, length] = s.source;
      console.log(
        `// ${s.kind} v${generated}+${generatedLength} <- o${start}+${length} ${JSON.stringify(s.text)}`,
      );
    }
    report(out.diagnostics);
    if (out.diagnostics.length > 0) status = 1;
  }
  return status;
};

const fmt = async (args: ReadonlyArray<string>): Promise<number> => {
  let check = false;
  let stdinPath: string | undefined;
  const paths: string[] = [];
  for (let i = 0; i < args.length; i++) {
    const arg = args[i] ?? "";
    if (arg === "--check") check = true;
    else if (arg === "--stdin-filepath") {
      stdinPath = args[++i];
      if (stdinPath === undefined) return usage(2);
    } else if (arg.startsWith("--")) return usage(2);
    else paths.push(arg);
  }
  const formatter = new Formatter();
  if (stdinPath !== undefined) {
    let source = "";
    for await (const chunk of process.stdin) source += String(chunk);
    const out = formatter.format(source, stdinPath);
    if (out.code === undefined) return 1;
    process.stdout.write(out.code);
    return 0;
  }
  if (paths.length === 0) return usage(2);
  let status = 0;
  for (const file of paths.flatMap(effectFiles)) {
    const source = readSource(file);
    if (source === undefined) {
      status = 1;
      continue;
    }
    const out = formatter.format(source, file);
    if (out.code === undefined) status = 1;
    else if (out.code === source) continue;
    else if (check) {
      console.log(file);
      status = 1;
    } else writeFileSync(file, out.code);
  }
  return status;
};

/**
 * Formats files, and reports each problem with a configuration file once. No code means that the
 * file must stay as it is: it has a syntax error, or the formatter would have changed its code.
 */
class Formatter {
  private readonly reported = new Set<string>();

  format(source: string, file: string): { code?: string } {
    const out = compiler().format(source, resolve(file));
    for (const problem of out.problems) {
      if (!this.reported.has(problem)) console.error(`effect-lang: ${problem}`);
      this.reported.add(problem);
    }
    report(out.diagnostics ?? []);
    if (out.bug !== undefined) console.error(out.bug);
    return out.code === undefined ? {} : { code: out.code };
  }
}

/** The `.effect` files at `path`, a file or a directory searched recursively. */
const effectFiles = (path: string): string[] => {
  let entries;
  try {
    if (!statSync(path).isDirectory()) return [path];
    entries = readdirSync(path, { withFileTypes: true });
  } catch {
    return [path];
  }
  return entries
    .map((e) => e.name)
    .sort()
    .flatMap((name) => {
      const child = join(path, name);
      if (statSync(child).isDirectory()) {
        const skip = name.startsWith(".") || ["node_modules", "target", "dist"].includes(name);
        return skip ? [] : effectFiles(child);
      }
      return name.endsWith(".effect") ? [child] : [];
    });
};

const readSource = (file: string): string | undefined => {
  try {
    return readFileSync(file, "utf8");
  } catch (e) {
    console.error(`effect-lang: cannot read ${file}: ${e instanceof Error ? e.message : e}`);
    return undefined;
  }
};

const report = (diagnostics: ReadonlyArray<Diagnostic>): void => {
  for (const d of diagnostics) console.error(d.text);
};
