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
    "(19,9) TS2322",
    "(24,28) TS2488",
    "(28,10) TS2769",
    "(31,36) TS2345",
    "(35,38) TS1360",
    "(43,10) TS2345",
    "(46,30) TS1360",
    "(53,6) TS2322",
    "(59,3) TS2304",
    "(62,33) TS2322",
    "(73,1) TS2741",
    "(76,37) TS2488",
    "(82,12) TS1360",
    "(89,4) TS2367",
    "(93,37) TS2322",
    "(96,3) TS1360",
    "(105,3) TS2339",
    "(106,1) TS2353",
    "(108,4) TS7022",
    "(108,1) TS7024",
    "(113,3) TS2322",
    "(116,61) TS2820",
    "(125,7) TS2339",
    "(132,7) TS2416",
    "(144,10) TS18048",
    "(154,10) TS2454",
  ]);
});
