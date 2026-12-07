// The effect-lang command of @effect-lang/core, run as a user runs it, on the programs in tests/cli.
import { spawnSync } from "node:child_process";
import { mkdtempSync, readFileSync, realpathSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

import { expect, test } from "vite-plus/test";

const bin = fileURLToPath(new URL("../packages/core/dist/bin/effect-lang.js", import.meta.url));
const programs = fileURLToPath(new URL("./cli/", import.meta.url));

interface Options {
  readonly runtime?: ReadonlyArray<string>;
  readonly cwd?: string;
  readonly input?: string;
}

const effectLang = (args: ReadonlyArray<string>, options: Options = {}) => {
  const [command = process.execPath, ...flags] = options.runtime ?? [];
  const result = spawnSync(command, [...flags, bin, ...args], {
    cwd: options.cwd ?? programs,
    encoding: "utf8",
    ...(options.input === undefined ? {} : { input: options.input }),
  });
  return { status: result.status, stdout: result.stdout, stderr: result.stderr };
};

const installed = (command: string): boolean => spawnSync(command, ["--version"]).status === 0;

const temporary = (): string => realpathSync(mkdtempSync(join(tmpdir(), "effect-lang-cli-")));

test("runs a .effect program with its arguments, compiling its imports", () => {
  expect(effectLang(["main.effect", "Ann", "nobody"])).toEqual({
    status: 0,
    stdout: "hello, Ann\nwho is nobody?\n",
    stderr: "",
  });
});

test("reports a runtime error at its line in the .effect file", () => {
  const result = effectLang(["crash.effect"]);
  expect(result.status).toBe(1);
  expect(result.stderr).toContain(`${join(programs, "crash.effect")}:10:10`);
});

test("stops at a compile error before running anything", () => {
  const dir = temporary();
  writeFileSync(join(dir, "broken.effect"), 'console.log("ran")\nif (true) console.log(1)\n');
  expect(effectLang(["broken.effect"], { cwd: dir })).toEqual({
    status: 1,
    stdout: "",
    stderr: `${join(dir, "broken.effect")}:2:11: effect1004: The body of 'if' needs braces\n`,
  });
});

test("--check runs a program whose project type-checks", () => {
  expect(effectLang(["--check", "main.effect", "Ann"])).toMatchObject({
    status: 0,
    stdout: "hello, Ann\n",
  });
});

test("--check stops at a type error before running", () => {
  const result = effectLang(["--check", "mistyped/mistyped.effect"]);
  expect(result.status).not.toBe(0);
  expect(result.stdout).toContain("mistyped/mistyped.effect(8,16): error TS1360");
  expect(result.stdout).not.toContain("hello");
});

test.skipIf(!installed("bun"))("runs under Bun", () => {
  expect(effectLang(["main.effect", "Ann", "nobody"], { runtime: ["bun"] })).toEqual({
    status: 0,
    stdout: "hello, Ann\nwho is nobody?\n",
    stderr: "",
  });
});

test.skipIf(!installed("deno"))("runs under Deno", () => {
  const result = effectLang(["main.effect", "Ann", "nobody"], {
    runtime: ["deno", "run", "--allow-all"],
  });
  expect(result).toMatchObject({ status: 0, stdout: "hello, Ann\nwho is nobody?\n" });
});

test("fmt formats files in place, and --check lists the files it would change", () => {
  const dir = temporary();
  const file = join(dir, "a.effect");
  writeFileSync(file, "const a = {x:1}\n");
  expect(effectLang(["fmt", "--check", "."], { cwd: dir })).toEqual({
    status: 1,
    stdout: "a.effect\n",
    stderr: "",
  });
  expect(effectLang(["fmt", "."], { cwd: dir }).status).toBe(0);
  expect(readFileSync(file, "utf8")).toBe("const a = { x: 1 }\n");
  expect(
    effectLang(["fmt", "--stdin-filepath", "b.effect"], { cwd: dir, input: "f( a )" }),
  ).toEqual({ status: 0, stdout: "f(a)\n", stderr: "" });
});

test("emit prints the generated TypeScript", () => {
  const result = effectLang(["emit", "greet.effect"]);
  expect(result.status).toBe(0);
  expect(result.stdout).toContain(
    'export const greet = $Effect.fn("greet")(function*(who: string) {',
  );
  expect(result.stdout).toContain("return yield* $Effect.fail(new Unknown({ who }))");
  // --map adds a line for each span: its kind, where it is in the output and in the source.
  const mapped = effectLang(["emit", "--map", "greet.effect"]);
  expect(mapped.stdout).toMatch(/^\/\/ Verbatim v\d+\+5 <- o\d+\+5 "greet"$/m);
});
