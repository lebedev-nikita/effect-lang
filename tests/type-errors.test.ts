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
    "(18,9) TS2322",
    "(23,28) TS2488",
    "(27,10) TS2769",
    "(30,36) TS2345",
    "(34,38) TS1360",
    "(42,10) TS2345",
    "(45,30) TS1360",
    "(52,6) TS2322",
    "(58,3) TS2304",
    "(61,33) TS2322",
    "(72,1) TS2741",
    "(75,37) TS2488",
    "(81,12) TS1360",
    "(88,4) TS2367",
    "(92,37) TS2322",
    "(95,3) TS1360",
    "(104,3) TS2339",
    "(105,1) TS2353",
    "(107,4) TS7022",
    "(107,1) TS7024",
    "(112,3) TS2322",
    "(115,61) TS2820",
    "(124,7) TS2339",
    "(131,7) TS2416",
  ]);
});
