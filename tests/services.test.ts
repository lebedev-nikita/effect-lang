// Services and layers.
import { Effect, Exit, Layer } from "effect";
import { expect, test } from "vite-plus/test";

import * as S from "./fixtures/services.effect";
// spec: services
test("a layer with parameters implements a service", async () => {
  const result = await Effect.runPromise(S.program().pipe(Effect.provide(S.app)));
  expect(result).toEqual({ names: ["Ann!", "Bob!"], total: 2 });
});

// spec: services
test("service accessors fail with the declared errors", async () => {
  const missing = await Effect.runPromiseExit(S.renameAll(["9"], "!").pipe(Effect.provide(S.app)));
  expect(Exit.isFailure(missing)).toBe(true);
});

// spec: services, resources
test("defer in a layer runs when the layer shuts down", async () => {
  const lines = await Effect.runPromise(
    Effect.gen(function* () {
      yield* Effect.scoped(Layer.build(S.UsersSeeded([]).pipe(Layer.provide(S.LogMemory))));
      return yield* S.logLines();
    }).pipe(Effect.provide(S.LogMemory)),
  );
  expect(lines).toEqual(["seeded 0", "users stopped"]);
});

// spec: services
test("a layer without parameters is a value, one with parameters makes a new layer per call", async () => {
  expect(S.CounterOnce).toBe(S.CounterOnce);
  expect(S.CounterFrom(1)).not.toBe(S.CounterFrom(1));
  const before = S.builds.count;
  expect(await Effect.runPromise(S.twoNext().pipe(Effect.provide(S.CounterOnce)))).toEqual([1, 2]);
  expect(await Effect.runPromise(S.twoNext().pipe(Effect.provide(S.CounterFrom(10))))).toEqual([
    11, 12,
  ]);
  expect(S.builds.count - before).toBe(2);
});

// spec: services
test("a layer body takes a service as a value", async () => {
  const program = Effect.gen(function* () {
    const greeting = yield* S.Greeter.greet("Ann");
    return { greeting, lines: yield* S.logLines() };
  });
  const result = await Effect.runPromise(
    program.pipe(Effect.provide(S.GreeterWithLog.pipe(Layer.provideMerge(S.LogMemory)))),
  );
  expect(result).toEqual({ greeting: "hello, Ann", lines: ["greeted Ann"] });
});

// spec: services
test("a method may have the name of an import that the layer body does not mention", async () => {
  const name = await Effect.runPromise(
    S.Paths.basename("a/b.txt").pipe(Effect.provide(S.PathsPosix)),
  );
  expect(name).toBe("b.txt");
  expect(S.fileName("c/d.txt")).toBe("d.txt");
});
