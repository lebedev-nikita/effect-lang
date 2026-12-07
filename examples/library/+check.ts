// Imports the built library the way a consumer would, and checks one success and one failure:
// at run time here, and in the types of the declarations through `tsc -p tsconfig.check.json`.
import { Cause, Effect, Exit } from "effect";

import { Empty, greet } from "effect-lang-example-library";

// The declarations give `greet` the error type `Empty`.
const failure: Effect.Error<ReturnType<typeof greet>> extends Empty ? true : false = true;

const ok = await Effect.runPromise(greet("Ann"));
const failed = await Effect.runPromiseExit(greet(""));
const error = Exit.isFailure(failed) ? Cause.squash(failed.cause) : undefined;
if (ok !== "hello, Ann" || !(error instanceof Empty) || !failure) {
  console.error("unexpected result", { ok, failed });
  process.exit(1);
}
console.log("library example works:", ok);
