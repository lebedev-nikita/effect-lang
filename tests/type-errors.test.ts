// Type errors in .effect files are reported by tsc at the line and column of the source.
import { execFileSync } from "node:child_process";
import { fileURLToPath } from "node:url";

import { expect, test } from "vite-plus/test";

const root = fileURLToPath(new URL("..", import.meta.url));

const tsc = (project: string): string => {
  try {
    return execFileSync("node", ["node_modules/typescript/bin/tsc", "-p", project, "--runExternalCode", "--pretty", "false"], {
      cwd: root,
      encoding: "utf8",
    });
  } catch (error) {
    return (error as { stdout: string }).stdout;
  }
};

test("errors point at the source", () => {
  const lines = tsc("tests/type-errors")
    .split("\n")
    .filter((l) => l.startsWith("tests/"))
    .map((l) => l.replace(/^tests\/type-errors\/cases\.effect/, "").replace(/: error (TS\d+): .*/, " $1"));
  expect(lines).toEqual([
    "(16,9) TS2322",
    "(21,10) TS2488",
    "(25,10) TS2769",
    "(28,36) TS2345",
    "(32,38) TS1360",
    "(38,10) TS2345",
    "(41,30) TS1360",
    "(46,6) TS2322",
    "(50,3) TS2304",
    "(53,33) TS2322",
  ]);
});
