// `throw`, `panic`, `try` and `catch`, `await` and the `try` marker.
import { Cause, Effect, Exit, Option } from "effect";
import { expect, test } from "vite-plus/test";

import * as E from "./fixtures/errors.effect";

const run = <A, E>(e: Effect.Effect<A, E>) => Effect.runPromise(e);
const exit = <A, E>(e: Effect.Effect<A, E>) => Effect.runPromiseExit(e);
// spec: try
test("tagged catch arms", async () => {
  expect(await run(E.lookup("1"))).toBe("user 1");
  expect(await run(E.lookup("missing"))).toBe("guest");
  expect(await run(E.lookup("slow"))).toBe("timed out after 5");
  const refused = await exit(E.lookup("banned"));
  expect(Exit.isFailure(refused) && Cause.squash(refused.cause)).toBeInstanceOf(E.Refused);
});

// spec: try
test("catch-all and several tags in one arm", async () => {
  expect(await run(E.lookupOrNull("missing"))).toBeNull();
  expect(await run(E.lookupOrNull("1"))).toBe("user 1");
  expect(await run(E.either("missing"))).toBe("soft failure");
  expect(await run(E.either("slow"))).toBe("soft failure");
});

// spec: throw
test("panic is a defect, not a typed error", async () => {
  const result = await exit(E.lookupOrNull("boom"));
  expect(Exit.isFailure(result) && Cause.hasDies(result.cause)).toBe(true);
});

// spec: blocks
test("return from inside catch leaves the function", async () => {
  expect(await run(E.greeting("1"))).toBe("hello, user 1");
  expect(await run(E.greeting("missing"))).toBe("hello, stranger");
  expect(await run(E.greeting("banned"))).toBe("go away");
});

// spec: await, try
test("the try marker and catch-all catch exceptions", async () => {
  expect(await run(E.parse('{"a":1}'))).toEqual({ a: 1 });
  const bad = await exit(E.parse("{"));
  expect(Exit.isFailure(bad)).toBe(true);
  expect(await run(E.parseOrDefault('{"n":7}'))).toBe(7);
  expect(await run(E.parseOrDefault("{"))).toBe("UnknownError");
});

// spec: await
test("await, await.signal and interruption", async () => {
  expect(await run(E.fetchValue("a"))).toBe("A");
  const failing = await exit(E.fetchFailing());
  expect(Exit.isFailure(failing)).toBe(true);
  const timedOut = await exit(E.withTimeout());
  expect(Exit.isFailure(timedOut)).toBe(true);
  expect(E.aborted).toEqual(["slow"]);
  expect(await run(E.deadline("1"))).toBe("user 1");
});

// spec: try, match
test("one binding for several tags, and throw as a match arm", async () => {
  expect(await run(E.failure("missing"))).toBe("NotFound");
  expect(await run(E.failure("slow"))).toBe("Timeout");
  expect(await run(E.failure("banned"))).toBe("spam");
  expect(await run(E.required(Option.some("a")))).toBe("A");
  const missing = await exit(E.required(Option.none()));
  expect(Exit.isFailure(missing) && Cause.squash(missing.cause)).toBeInstanceOf(E.NotFound);
});

// spec: throw
test("panic in a plain function is a defect that no catch handles", async () => {
  expect(await run(E.positiveOrZero(2))).toBe(2);
  const caught = await exit(E.positiveOrZero(-1));
  expect(Exit.isFailure(caught) && Cause.hasDies(caught.cause)).toBe(true);
  const marked = await exit(E.positiveMarked(-1));
  expect(Exit.isFailure(marked) && Cause.hasDies(marked.cause)).toBe(true);
  expect(() => E.positiveOrNull(-1)).toThrow("not positive");
  expect(E.positiveOrNull(3)).toBe(3);
  const later = await exit(E.positiveLater(-1));
  expect(Exit.isFailure(later) && Cause.squash(later.cause)).toBeInstanceOf(RangeError);
  expect(await run(E.positiveLater(4))).toBe(4);
});

// spec: await
test("an exception arrives as an UnknownError with the exception in cause", async () => {
  const bad = await exit(E.parse("{"));
  const error = Exit.isFailure(bad) ? Cause.squash(bad.cause) : undefined;
  expect(error).toBeInstanceOf(Cause.UnknownError);
  expect((error as Cause.UnknownError).cause).toBeInstanceOf(SyntaxError);
});

// spec: throw
test("a plain function's throw is caught by catch (e), and panic throws the marked Error", async () => {
  expect(await run(E.caughtFromPlain(""))).toBe("UnknownError");
  expect(await run(E.caughtFromPlain("a"))).toBe("a");
  let thrown: unknown;
  try {
    E.checkedPositive(-1);
  } catch (e) {
    thrown = e;
  }
  expect(thrown).toBeInstanceOf(RangeError);
  expect(Symbol.for("effect-lang/panic") in (thrown as object)).toBe(true);
  expect(E.checkedPositive(2)).toBe(2);
});

// spec: try
test("a try with tagged arms only leaves an exception a defect", async () => {
  expect(await run(E.tagsOnly("missing", "{}"))).toBeNull();
  const thrown = await exit(E.tagsOnly("1", "{"));
  expect(Exit.isFailure(thrown) && Cause.hasDies(thrown.cause)).toBe(true);
  expect(E.lookupFailsOnlyWithRefused).toBe(true);
});

// spec: throw, values
test("a panic that ends a block or an fn body keeps the value's type", async () => {
  expect(await run(E.findOrDie("1"))).toBe("user 1");
  const missing = await exit(E.findOrDie("missing"));
  expect(Exit.isFailure(missing) && Cause.hasDies(missing.cause)).toBe(true);
  expect(await run(E.nameOrDie(1))).toBe("one");
  const unnamed = await exit(E.nameOrDie(2));
  expect(Exit.isFailure(unnamed) && Cause.hasDies(unnamed.cause)).toBe(true);
  const scoped = await exit(E.scopeOrDie());
  expect(Exit.isFailure(scoped) && Cause.hasDies(scoped.cause)).toBe(true);
  expect(await run(E.positiveOrDie(2))).toBe(2);
  const negative = await exit(E.positiveOrDie(-1));
  expect(Exit.isFailure(negative) && Cause.hasDies(negative.cause)).toBe(true);
});

// spec: try, throw
test("catch without a binding handles what catch (e) handles, and passes a panic on", async () => {
  expect(await run(E.lookupOrDefault("1"))).toBe("user 1");
  expect(await run(E.lookupOrDefault("missing"))).toBe("guest");
  expect(await run(E.lookupOrDefault("banned"))).toBe("unavailable");
  expect(await run(E.parseOrNull('{"a":1}'))).toEqual({ a: 1 });
  expect(await run(E.parseOrNull("{"))).toBeNull();
  const died = await exit(E.positiveOrNone(-1));
  expect(Exit.isFailure(died) && Cause.hasDies(died.cause)).toBe(true);
  expect(await run(E.positiveOrNone(2))).toBe(2);
  expect(E.lengthOrZero("abc")).toBe(3);
  expect(E.lengthOrZero("")).toBe(0);
  expect(() => E.positiveOrMinus(-1)).toThrow("not positive");
  expect(E.positiveOrMinus(5)).toBe(5);
});
