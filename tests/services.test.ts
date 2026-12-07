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
