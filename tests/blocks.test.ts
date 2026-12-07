// Blocks: their completions, and blocks used as values.
import { Effect } from "effect";
import { expect, test } from "vite-plus/test";

import * as B from "./fixtures/blocks.effect";
import * as D from "./fixtures/data.effect";
import * as E from "./fixtures/errors.effect";
import * as F from "./fixtures/functions.effect";

const run = <A, E>(e: Effect.Effect<A, E>) => Effect.runPromise(e);
// spec: run, values, data
test("division after !, match with only _, and empty arrays from match", async () => {
  expect(await Effect.runPromise(F.half(3))).toBe(0.5);
  expect(B.onlyDefault(2)).toBe("any 2");
  expect(B.emptyBranch(0)).toEqual([]);
  expect(B.emptyBranch(2)).toEqual([2]);
  expect(new D.Symbol({ ticker: "X" }).ticker).toBe("X");
});

// spec: values
test("blocks keep short-circuiting and evaluation order", async () => {
  const log: string[] = [];
  expect(await Effect.runPromise(B.assignsOnlyWhenNeeded(log, "cached"))).toBe("cached");
  expect(log).toEqual([]);
  expect(await Effect.runPromise(B.assignsOnlyWhenNeeded(log))).toBe("fresh");
  expect(log).toEqual(["computed"]);
  const order: string[] = [];
  expect(await Effect.runPromise(B.objectOrder(order))).toEqual({
    first: "first",
    second: "second",
  });
  expect(order).toEqual(["first", "second"]);
});

// spec: values
test("an assignment evaluates its target before a value that needs statements", async () => {
  const log: string[] = [];
  expect(await Effect.runPromise(B.keyBeforeValue(log, 1))).toEqual({ key: "value" });
  expect(log).toEqual(["key", "value"]);
});

// spec: try, blocks
test("statement try, early return in a value try, and try at the end", async () => {
  expect(await run(E.notify("1", []))).toEqual(["user 1"]);
  expect(await run(E.notify("missing", []))).toEqual(["nobody"]);
  expect(await run(B.early("root"))).toBe("admin");
  expect(await run(B.early("1"))).toBe("hello, user 1");
  expect(await run(B.early("12345"))).toBe("hello, long");
  expect(await run(B.early("missing"))).toBe("hello, guest");
  expect(await run(B.tailTry("1"))).toBe("user 1");
  expect(await run(B.tailTry("missing"))).toBeNull();
});

// spec: blocks
test("break, continue and return inside try in a loop", async () => {
  expect(await run(B.firstFound(["1", "missing", "2"]))).toBe("user 1,user 2");
  expect(await run(B.firstFound(["1", "banned", "2"]))).toBe("user 1");
  expect(await run(B.firstFound(["1", "slow", "2"]))).toBe("timeout");
});

// spec: blocks, values
test("a try gives the value that code after it assigns", async () => {
  expect(await run(B.lastFound(["1", "missing", "2"]))).toBe("user 2 2");
  expect(await run(B.lastFound(["1", "stop", "2"]))).toBe("user stop 2");
  expect(await run(B.lastFound(["1", "slow", "2"]))).toBe("timeout 1");
  expect(await run(B.lastFound(["missing"]))).toBe("undefined 0");
  expect(await run(B.nested("1"))).toBe("USER 1 1");
  expect(await run(B.nested("missing"))).toBe("GUEST 2");
  expect(await run(B.nested("slow"))).toBe("SLOW 3");
});
