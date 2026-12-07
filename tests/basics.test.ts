import { Effect } from "effect";
import { expect, test } from "vite-plus/test";

import * as B from "./fixtures/basics.effect";

const run = <A, E>(e: Effect.Effect<A, E>) => Effect.runPromise(e);

test("plain functions", () => {
  expect(B.double(2)).toBe(4);
  expect(B.triple(2)).toBe(6);
  expect(B.label(1)).toBe("item");
  expect(B.label(2)).toBe("items");
  expect(B.counter.next()).toBe(2);
  expect(B.modes).toEqual(["read", "write"]);
});

test("fn runs effects and returns with return", async () => {
  expect(await run(B.add(1, 2))).toBe(3);
  expect(await run(B.sumAll([1, 2, 3]))).toBe(6);
  expect(await run(B.firstEven([1, 3, 4, 5]))).toBe(4);
  expect(await run(B.firstEven([1, 3]))).toBe(-1);
});

test("loops", async () => {
  expect(await run(B.countdown(2))).toEqual([2, 1, 0, 0, 20]);
});

test("conditional operator", async () => {
  expect(await run(B.describe(500))).toBe("500 is big and items");
  expect(await run(B.describe(50))).toBe("50 is medium and items");
  expect(await run(B.describe(1))).toBe("1 is small and item");
  expect(await run(B.conditional(true))).toBe(2);
  expect(await run(B.conditional(false))).toBe(0);
});

test("a function without return gives undefined", async () => {
  expect(await run(B.noValue(1))).toBeUndefined();
  const log: string[] = [];
  expect(await run(B.logged(log))).toBeUndefined();
  expect(log).toEqual(["called"]);
});

test("signatures", async () => {
  expect(await run(B.checked(5))).toBe("5");
  expect(await run(B.typedResult(true))).toEqual({ kind: "a" });
  expect(await run(B.typedResult(false))).toEqual({ kind: "b" });
});

test("templates, pipe and anonymous fn", async () => {
  expect(await run(B.template("ann"))).toBe("hello 3 ANN");
  const attempts = { count: 0 };
  expect(await run(B.retried(attempts))).toBe(3);
  expect(await run(B.anonymous(1))).toBe(2);
  expect(await run(B.nullish(undefined))).toBe("fallback");
});

test("truthiness and assignment as an expression", async () => {
  expect(await run(B.truthy("abc"))).toBe(3);
  expect(await run(B.truthy(""))).toBe(0);
  expect(await run(B.truthy(undefined))).toBe(-1);
  expect(await run(B.chained())).toEqual([2, 3, 2]);
});

test("each", async () => {
  expect(B.evens([1, 2, 3, 4, 12, 6])).toEqual([20, 40]);
  expect(await run(B.doubled([1, 2]))).toEqual([2, 4]);
  expect(await run(B.doubledPar([0, 1, 2]))).toEqual([2, 4]);
});

test("generic fn", async () => {
  const n: number | undefined = await Effect.runPromise(B.firstOf([1, 2]));
  expect(n).toBe(1);
  const p: readonly [string, number] = await Effect.runPromise(B.pair("a", 1));
  expect(p).toEqual(["a", 1]);
});

test("division after !, match with only _, and empty arrays from match", async () => {
  expect(await Effect.runPromise(B.half(3))).toBe(0.5);
  expect(B.onlyDefault(2)).toBe("any 2");
  expect(B.emptyBranch(0)).toEqual([]);
  expect(B.emptyBranch(2)).toEqual([2]);
  expect(new B.Symbol({ ticker: "X" }).ticker).toBe("X");
});

test("blocks keep short-circuiting and evaluation order", async () => {
  const log: string[] = [];
  expect(await Effect.runPromise(B.assignsOnlyWhenNeeded(log, "cached"))).toBe("cached");
  expect(log).toEqual([]);
  expect(await Effect.runPromise(B.assignsOnlyWhenNeeded(log))).toBe("fresh");
  expect(log).toEqual(["computed"]);
  const order: string[] = [];
  expect(await Effect.runPromise(B.objectOrder(order))).toEqual({ first: "first", second: "second" });
  expect(order).toEqual(["first", "second"]);
});

test("an assignment evaluates its target before a value that needs statements", async () => {
  const log: string[] = [];
  expect(await Effect.runPromise(B.keyBeforeValue(log, 1))).toEqual({ key: "value" });
  expect(log).toEqual(["key", "value"]);
});

test("jumps as match arms", async () => {
  expect(B.sumUntilZero([1, -1, 2, 0, 5])).toBe(3);
  expect(await Effect.runPromise(B.firstLong(["a", "abcd", "xyzzy"]))).toBe("abcd");
  expect(await Effect.runPromise(B.firstLong(["a"]))).toBe("none");
});

test("a do … while condition that is a block", () => {
  expect(B.countSkipping(4)).toEqual([4, 3]);
  expect(B.countSkipping(1)).toEqual([1, 1]);
});
