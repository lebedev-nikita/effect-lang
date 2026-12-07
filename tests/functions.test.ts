// `fn`, signatures, `!` and call statements.
import { Effect } from "effect";
import { expect, test } from "vite-plus/test";

import * as C from "./fixtures/control.effect";
import * as F from "./fixtures/functions.effect";
import * as T from "./fixtures/typescript.effect";

const run = <A, E>(e: Effect.Effect<A, E>) => Effect.runPromise(e);
// spec: fn, run
test("fn runs effects and returns with return", async () => {
  expect(await run(F.add(1, 2))).toBe(3);
  expect(await run(F.sumAll([1, 2, 3]))).toBe(6);
  expect(await run(C.firstEven([1, 3, 4, 5]))).toBe(4);
  expect(await run(C.firstEven([1, 3]))).toBe(-1);
});

// spec: fn, statements
test("a function without return gives undefined", async () => {
  expect(await run(F.noValue(1))).toBeUndefined();
  const log: string[] = [];
  expect(await run(F.logged(log))).toBeUndefined();
  expect(log).toEqual(["called"]);
});

// spec: signatures
test("signatures", async () => {
  expect(await run(F.checked(5))).toBe("5");
  expect(await run(F.typedResult(true))).toEqual({ kind: "a" });
  expect(await run(F.typedResult(false))).toEqual({ kind: "b" });
});

// spec: fn, run
test("templates, pipe and anonymous fn", async () => {
  expect(await run(F.template("ann"))).toBe("hello 3 ANN");
  const attempts = { count: 0 };
  expect(await run(F.retried(attempts))).toBe(3);
  expect(await run(F.anonymous(1))).toBe(2);
  expect(await run(T.nullish(undefined))).toBe("fallback");
});

// spec: fn
test("generic fn", async () => {
  const n: number | undefined = await Effect.runPromise(F.firstOf([1, 2]));
  expect(n).toBe(1);
  const p: readonly [string, number] = await Effect.runPromise(F.pair("a", 1));
  expect(p).toEqual(["a", 1]);
});

// spec: fn
test("the arguments of .pipe see the parameters", async () => {
  expect(await run(F.retriedUpTo(5, { count: 0 }))).toBe(3);
  const once = await Effect.runPromiseExit(F.retriedUpTo(1, { count: 0 }));
  expect(once._tag).toBe("Failure");
});

// spec: fn
test(".pipe keeps optional, default, rest, destructured and generic parameters", async () => {
  expect(await run(F.labelled("a"))).toBe("a");
  expect(await run(F.labelled("a", "b"))).toBe("ab");
  expect(await run(F.repeated("ab"))).toBe("abab");
  expect(await run(F.repeated("ab", 1, "c", "d"))).toBe("ab c d");
  expect(await run(F.joined({ first: "Ann" }, ["B."]))).toBe("Ann B.");
  expect(await run(F.joined({ first: "Ann", last: "Lee" }, []))).toBe("Ann Lee");
  const first: number = await run(F.firstOr([] as number[], 3));
  expect(first).toBe(3);
  const word: string = await run(F.firstOr(["x"], "y"));
  expect(word).toBe("x");
});

// spec: signatures
test("recursion and a cycle of fns with full signatures", async () => {
  expect(await run(F.factorial(5))).toBe(120);
  expect(await run(F.isEven(10))).toBe(true);
  expect(await run(F.isOdd(7))).toBe(true);
});
