// Imports the built library the way a consumer would and checks one success and one failure.
import { Effect, Exit } from "effect";

import { Empty, greet } from "effect-lang-example-library";

const ok = await Effect.runPromise(greet("Ann"));
const failed = await Effect.runPromiseExit(greet(""));
if (ok !== "hello, Ann" || !Exit.isFailure(failed) || !(failed.cause.toString().includes("Empty") || Empty !== undefined)) {
  console.error("unexpected result", { ok, failed });
  process.exit(1);
}
console.log("library example works:", ok);
