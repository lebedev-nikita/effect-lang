// The disk cache of the loader in @effect-lang/core, `node --import @effect-lang/core/register`
// and Bun's preload of it. Each test runs programs in a project of its own, with a copy of the
// package whose compiler it can replace by one that throws when it is loaded: a run that needs
// the compiler then fails, and one that takes every file from the cache does not.
import { spawn, spawnSync } from "node:child_process";
import {
  cpSync,
  existsSync,
  mkdirSync,
  mkdtempSync,
  readdirSync,
  readFileSync,
  realpathSync,
  renameSync,
  rmSync,
  symlinkSync,
  utimesSync,
  writeFileSync,
} from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

import { afterAll, describe, expect, test } from "vite-plus/test";

const root = fileURLToPath(new URL("..", import.meta.url));
const installed = (command: string): boolean => spawnSync(command, ["--version"]).status === 0;

const LOADED = "the compiler was loaded";
/** Each test runs a dozen processes, which take a while when the other tests run too. */
const TIMEOUT = 30_000;

const temporary: string[] = [];
afterAll(() => {
  for (const dir of temporary) rmSync(dir, { recursive: true, force: true });
});

interface Run {
  readonly status: number | null;
  readonly stdout: string;
  readonly stderr: string;
}

/** A project with `src/main.effect`, which prints the key of the service in `src/names.effect`. */
class Project {
  readonly dir = realpathSync(mkdtempSync(join(tmpdir(), "effect-lang-cache-")));
  readonly core = join(this.dir, "node_modules", "@effect-lang", "core");
  readonly cache = join(this.dir, "node_modules", ".cache", "effect-lang");
  private readonly glue = join(this.core, "wasm", "effect_lang_wasm.js");
  private readonly runtime: ReadonlyArray<string>;

  constructor(runtime: ReadonlyArray<string>) {
    this.runtime = runtime;
    temporary.push(this.dir);
    for (const part of ["package.json", "dist", "wasm"]) {
      cpSync(join(root, "packages", "core", part), join(this.core, part), { recursive: true });
    }
    symlinkSync(join(root, "node_modules", "effect"), join(this.dir, "node_modules", "effect"));
    this.write("package.json", JSON.stringify({ name: "cached", type: "module" }));
    this.write("src/names.effect", "export service Names {\n  fn known(who: string): boolean\n}\n");
    this.write(
      "src/main.effect",
      'import { Names } from "./names.effect"\n\nconsole.log(Names.key)\n',
    );
    this.write("empty.ts", "console.log('empty')\n");
    // Prints what the loader gives for a file.
    this.write(
      "load.mjs",
      'import { load } from "./node_modules/@effect-lang/core/dist/src/compile.js"\n' +
        "process.stdout.write(load(process.argv[2]))\n",
    );
  }

  write(file: string, text: string): void {
    mkdirSync(join(this.dir, file, ".."), { recursive: true });
    writeFileSync(join(this.dir, file), text);
  }

  /** Runs `file` with the loader. */
  run(file = "src/main.effect", env: Record<string, string> = {}): Run {
    const [command = "", ...flags] = this.runtime;
    const result = spawnSync(command, [...flags, file], {
      cwd: this.dir,
      encoding: "utf8",
      env: { ...process.env, EFFECT_LANG_DISABLE_CACHE: "", ...env },
    });
    return { status: result.status, stdout: result.stdout, stderr: result.stderr };
  }

  /** Runs `src/main.effect` in `count` processes at once, and gives what each printed. */
  async runAtOnce(count: number): Promise<ReadonlyArray<string>> {
    const [command = "", ...flags] = this.runtime;
    const runs = Array.from({ length: count }, () => {
      const child = spawn(command, [...flags, "src/main.effect"], {
        cwd: this.dir,
        env: { ...process.env, EFFECT_LANG_DISABLE_CACHE: "" },
        stdio: ["ignore", "pipe", "inherit"],
      });
      let stdout = "";
      child.stdout.on("data", (chunk) => (stdout += String(chunk)));
      return new Promise<string>((done) => child.on("close", () => done(stdout)));
    });
    return Promise.all(runs);
  }

  /** What the loader gives for `file`. */
  load(file: string, env: Record<string, string> = {}): Run {
    const [command = ""] = this.runtime;
    const result = spawnSync(command, ["load.mjs", join(this.dir, file)], {
      cwd: this.dir,
      encoding: "utf8",
      env: { ...process.env, EFFECT_LANG_DISABLE_CACHE: "", ...env },
    });
    return { status: result.status, stdout: result.stdout, stderr: result.stderr };
  }

  /** Runs `f` with a compiler that throws when it is loaded. */
  withoutCompiler<A>(f: () => A): A {
    const glue = readFileSync(this.glue, "utf8");
    writeFileSync(this.glue, `throw new Error(${JSON.stringify(LOADED)})\n`);
    try {
      return f();
    } finally {
      writeFileSync(this.glue, glue);
    }
  }

  /** Whether running `src/main.effect` takes every file from the cache. */
  hits(): boolean {
    const run = this.withoutCompiler(() => this.run());
    if (run.status === 0) return true;
    expect(run.stderr).toContain(LOADED);
    return false;
  }

  entries(): string[] {
    return existsSync(this.cache) ? readdirSync(this.cache).sort() : [];
  }

  entry(name: string): string {
    const file = this.entries().find((e) => e.startsWith(`${name}-`));
    if (file === undefined) throw new Error(`no entry for ${name}`);
    return join(this.cache, file);
  }
}

const runtimes = [
  { name: "Node", command: [process.execPath, "--import", "@effect-lang/core/register"] },
  { name: "Bun", command: ["bun", "--preload", "@effect-lang/core/register"] },
];

describe.each(runtimes)("under $name", ({ name, command }) => {
  const it = test.skipIf(name === "Bun" && !installed("bun"));
  const ok = { status: 0, stdout: "cached/src/names/Names\n", stderr: "" };

  it(
    "keeps each file in node_modules/.cache/effect-lang and runs from it without the compiler",
    () => {
      const project = new Project(command);
      expect(project.hits()).toBe(false);
      expect(project.run()).toEqual(ok);
      expect(project.entries()).toEqual([
        expect.stringMatching(/^main\.effect-\w+\.json$/),
        expect.stringMatching(/^names\.effect-\w+\.json$/),
      ]);
      expect(project.withoutCompiler(() => project.run())).toEqual(ok);
    },
    TIMEOUT,
  );

  it(
    "gives from the cache what the compiler gives, the code and the source map apart",
    () => {
      const project = new Project(command);
      const fresh = project.load("src/names.effect", { EFFECT_LANG_DISABLE_CACHE: "1" });
      expect(fresh.status).toBe(0);
      expect(project.entries()).toEqual([]);
      expect(project.load("src/names.effect")).toEqual(fresh);
      expect(project.withoutCompiler(() => project.load("src/names.effect"))).toEqual(fresh);
      const file = join(project.dir, "src/names.effect");
      const compiled = createRequire(import.meta.url)("@effect-lang/core").compile(
        readFileSync(file, "utf8"),
        file,
      );
      const entry = JSON.parse(readFileSync(project.entry("names.effect"), "utf8"));
      expect({ code: entry.code, map: entry.map }).toEqual({
        code: compiled.code,
        map: compiled.map,
      });
    },
    TIMEOUT,
  );

  it(
    "compiles a file again when its text, its package or the compiler changes",
    () => {
      const project = new Project(command);
      expect(project.run()).toEqual(ok);
      expect(project.hits()).toBe(true);

      project.write(
        "src/names.effect",
        `// changed\n${readFileSync(join(project.dir, "src/names.effect"))}`,
      );
      expect(project.hits()).toBe(false);
      expect(project.run()).toEqual(ok);
      expect(project.hits()).toBe(true);

      // The name of the nearest package.json starts the service keys.
      project.write("package.json", JSON.stringify({ name: "renamed", type: "module" }));
      expect(project.hits()).toBe(false);
      expect(project.run().stdout).toBe("renamed/src/names/Names\n");
      project.write("src/package.json", JSON.stringify({ name: "inner", type: "module" }));
      expect(project.hits()).toBe(false);
      expect(project.run().stdout).toBe("inner/names/Names\n");
      expect(project.hits()).toBe(true);

      // A new build of the compiler writes a new file.
      const wasm = join(project.core, "wasm", "effect_lang_wasm_bg.wasm");
      utimesSync(wasm, new Date(2001, 0, 1), new Date(2001, 0, 1));
      expect(project.hits()).toBe(false);
      expect(project.run().stdout).toBe("inner/names/Names\n");
      expect(project.hits()).toBe(true);
      // So does an install of the same version, even one that keeps the times of the tarball.
      cpSync(wasm, `${wasm}.new`);
      renameSync(`${wasm}.new`, wasm);
      utimesSync(wasm, new Date(2001, 0, 1), new Date(2001, 0, 1));
      expect(project.hits()).toBe(false);
      expect(project.run().stdout).toBe("inner/names/Names\n");
      expect(project.hits()).toBe(true);
    },
    TIMEOUT,
  );

  it(
    "compiles a file again when its entry is truncated or unreadable",
    () => {
      const project = new Project(command);
      expect(project.run()).toEqual(ok);
      const entry = project.entry("names.effect");
      const text = readFileSync(entry, "utf8");
      for (const broken of [text.slice(0, text.length / 2), "", "null", "[]", '{"format":1}']) {
        writeFileSync(entry, broken);
        expect(project.hits()).toBe(false);
        expect(project.run()).toEqual(ok);
        expect(readFileSync(entry, "utf8")).toBe(text);
      }
    },
    TIMEOUT,
  );

  it(
    "gives each of several processes that start at once a whole entry",
    async () => {
      const project = new Project(command);
      expect(await project.runAtOnce(8)).toEqual(Array(8).fill(ok.stdout));
      expect(project.entries()).toHaveLength(2);
      for (const name of ["main.effect", "names.effect"]) {
        expect(JSON.parse(readFileSync(project.entry(name), "utf8"))).toHaveProperty("code");
      }
      expect(project.withoutCompiler(() => project.run())).toEqual(ok);
    },
    TIMEOUT,
  );

  it(
    "does not load the compiler in a process that loads no .effect file",
    () => {
      const project = new Project(command);
      expect(project.withoutCompiler(() => project.run("empty.ts"))).toEqual({
        status: 0,
        stdout: "empty\n",
        stderr: "",
      });
    },
    TIMEOUT,
  );

  it(
    "is off with EFFECT_LANG_DISABLE_CACHE=1",
    () => {
      const project = new Project(command);
      const off = { EFFECT_LANG_DISABLE_CACHE: "1" };
      expect(project.run("src/main.effect", off)).toEqual(ok);
      expect(existsSync(join(project.dir, "node_modules", ".cache"))).toBe(false);
      expect(project.run()).toEqual(ok);
      const run = project.withoutCompiler(() => project.run("src/main.effect", off));
      expect(run.stderr).toContain(LOADED);
    },
    TIMEOUT,
  );

  it(
    "runs without a cache when node_modules/.cache cannot be written",
    () => {
      const project = new Project(command);
      project.write("node_modules/.cache", "a file, not a directory");
      expect(project.run()).toEqual(ok);
      expect(project.run()).toEqual(ok);
      expect(project.hits()).toBe(false);
    },
    TIMEOUT,
  );
});

test("runs without a cache when no directory above the file has a node_modules", () => {
  const dir = realpathSync(mkdtempSync(join(tmpdir(), "effect-lang-cache-")));
  temporary.push(dir);
  writeFileSync(join(dir, "main.effect"), 'console.log("ran")\n');
  const register = join(root, "packages", "core", "dist", "src", "register.js");
  const result = spawnSync(process.execPath, ["--import", register, "main.effect"], {
    cwd: dir,
    encoding: "utf8",
  });
  expect(result.stdout).toBe("ran\n");
  expect(readdirSync(dir)).toEqual(["main.effect"]);
});
