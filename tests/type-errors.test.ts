// Type errors in .effect files are reported by tsc at the line and column of the source. Each case
// in tests/type-errors/cases.effect marks the errors it expects with a comment on their line.
import { execFileSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { fileURLToPath } from "node:url";

import { expect, test } from "vite-plus/test";

const root = fileURLToPath(new URL("..", import.meta.url));

const tsc = (project: string): string => {
  try {
    return execFileSync(
      "node",
      ["node_modules/typescript/bin/tsc", "-p", project, "--runExternalCode", "--pretty", "false"],
      {
        cwd: root,
        encoding: "utf8",
      },
    );
  } catch (error) {
    return (error as { stdout: string }).stdout;
  }
};

/**
 * `(line,column) TS1234` for each mark `// error TS1234 at column` after code, which marks its own
 * line, and `// error ^ TS1234 at column` alone on a line, which marks the line above.
 */
const expected = (file: string): string[] =>
  readFileSync(new URL(file, import.meta.url), "utf8")
    .split("\n")
    .flatMap((text, i) => {
      const mark = /\/\/ error (\^ )?(.*)$/.exec(text);
      if (mark === null) return [];
      const line = mark[1] === undefined ? i + 1 : i;
      return [...(mark[2] ?? "").matchAll(/(TS\d+) at (\d+)/g)].map(
        (m) => `(${line},${m[2]}) ${m[1]}`,
      );
    });

test("errors point at the source", () => {
  const reported = tsc("tests/type-errors")
    .split("\n")
    .filter((l) => l.startsWith("tests/"))
    .map((l) =>
      l.replace(/^tests\/type-errors\/cases\.effect/, "").replace(/: error (TS\d+): .*/, " $1"),
    );
  const sorted = (xs: string[]) => [...xs].sort();
  expect(sorted(reported)).toEqual(sorted(expected("./type-errors/cases.effect")));
});
