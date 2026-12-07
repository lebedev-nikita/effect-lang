// Built by Vite with the plugin, then run from dist.
import { Effect } from "effect";

import { greet, NamesOf } from "./greet.effect";

console.log(await Effect.runPromise(greet("Ann").pipe(Effect.provide(NamesOf(["Ann"])))));
