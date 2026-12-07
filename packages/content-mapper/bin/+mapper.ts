// The content mapper process: reads framed JSON-RPC requests from stdin and answers on stdout.
// All protocol handling is in @effect-lang/core; this file only frames messages.
import { createRequire } from "node:module";

import { serve } from "./frame.ts";

const { handle } = createRequire(import.meta.url)(
  "@effect-lang/core",
) as typeof import("@effect-lang/core");

serve("effect-lang content mapper", handle);
