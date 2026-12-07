#!/usr/bin/env node
// The effect-lang command; see `effect-lang --help`.
import { main } from "../src/cli.ts";

const code = await main(process.argv.slice(2));
if (code !== undefined) process.exitCode = code;
