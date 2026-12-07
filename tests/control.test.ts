// `if`, loops, and jumps as `match` arms.
import { Effect } from "effect";
import { expect, test } from "vite-plus/test";

import * as C from "./fixtures/control.effect";

const run = <A, E>(e: Effect.Effect<A, E>) => Effect.runPromise(e);
// spec: loops
test("loops", async () => {
  expect(await run(C.countdown(2))).toEqual([2, 1, 0, 0, 20]);
});

// spec: match
test("jumps as match arms", async () => {
  expect(C.sumUntilZero([1, -1, 2, 0, 5])).toBe(3);
  expect(await Effect.runPromise(C.firstLong(["a", "abcd", "xyzzy"]))).toBe("abcd");
  expect(await Effect.runPromise(C.firstLong(["a"]))).toBe("none");
});

// spec: loops
test("a do … while condition that is a block", () => {
  expect(C.countSkipping(4)).toEqual([4, 3]);
  expect(C.countSkipping(1)).toEqual([1, 1]);
});

// spec: loops
test("a while condition that is a block, and else if", () => {
  expect(C.drain(["a", "b", "stop", "c"])).toEqual(["a", "b"]);
  expect(C.sign(2)).toBe("positive");
  expect(C.sign(-2)).toBe("negative");
  expect(C.sign(0)).toBe("zero");
});
