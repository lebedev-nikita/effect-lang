// What the idioms of the agent skill rely on.
import { Cause, Effect, Exit } from "effect";
import { expect, test } from "vite-plus/test";

import * as I from "./fixtures/idioms.effect";

const run = <A, E>(e: Effect.Effect<A, E>) => Effect.runPromise(e);
const exit = <A, E>(e: Effect.Effect<A, E>) => Effect.runPromiseExit(e);
const failure = (e: Exit.Exit<unknown, unknown>) =>
  Exit.isFailure(e) ? Cause.squash(e.cause) : undefined;
const isPanic = (e: unknown) =>
  typeof e === "object" && e !== null && Symbol.for("effect-lang/panic") in e;

// spec: run
test("an effect on the right of a short circuit runs only when the operator evaluates it", async () => {
  I.log.length = 0;
  expect(await run(I.shortCircuits(false, "cached"))).toEqual([false, "or", "cached", "else"]);
  expect(I.log.splice(0)).toEqual(["or", "else"]);
  expect(await run(I.shortCircuits(true, undefined))).toEqual(["and", true, "nullish", "then"]);
  expect(I.log.splice(0)).toEqual(["and", "nullish", "then", "statement"]);
});

// spec: fn, services
test("a named fn runs in a span of its name, and an anonymous one in its caller's", async () => {
  expect(await run(I.spanNames().pipe(Effect.provide(I.NamedLive)))).toEqual([
    "traced",
    "spanNames",
    "custom",
    "Named.method Named.method",
  ]);
});

// spec: throw
test("the language passes a panic on, and code outside it can catch the panic", async () => {
  for (const e of [I.throughMarker(), I.throughCatch()]) {
    const result = await exit(e);
    expect(Exit.isFailure(result) && Cause.hasDies(result.cause)).toBe(true);
  }
  expect(await run(I.throughEffectTry())).toBe(-1);
  const mapped = failure(await exit(I.throughTryPromise()));
  expect(mapped).toMatchObject({ _tag: "Unexpected" });
  expect(isPanic((mapped as { cause: unknown }).cause)).toBe(true);
  let thrown: unknown;
  try {
    I.boom();
  } catch (e) {
    thrown = e;
  }
  expect(thrown).toBeInstanceOf(Error);
  expect((thrown as Error).message).toBe("boom");
  expect(isPanic(thrown)).toBe(true);
});

// spec: try
test("after await the error is an UnknownError, and its cause is the exception", async () => {
  const wrapped = failure(await exit(I.wrapped())) as { cause: unknown };
  expect(wrapped.cause).toBeInstanceOf(Cause.UnknownError);
  const unwrapped = failure(await exit(I.unwrapped())) as { cause: unknown };
  expect(unwrapped.cause).toBeInstanceOf(RangeError);
});

// spec: match, resources, services
test("match narrows, release follows a plain value, and a functional service takes fn methods", async () => {
  expect(I.apply(1, { type: "add", n: 2 })).toBe(3);
  expect(I.apply(1, { type: "add", n: 2 }, { type: "reset" })).toBe(0);
  expect(await run(I.usedHandle())).toBe(false);
  expect(await run(I.count().pipe(Effect.provide(I.CounterLive)))).toBe(23);
});
