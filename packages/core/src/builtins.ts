// The built-in modules the loader uses, taken when it first needs them rather than imported.
// Bun builds node:fs, node:path and node:url when a module first asks for them, which takes it
// about 1.5 ms, and a preload in bunfig.toml runs in every Bun process of a project, whether it
// loads .effect files or not. Node has them loaded already.
export const fs = (): typeof import("node:fs") => process.getBuiltinModule("node:fs");
export const path = (): typeof import("node:path") => process.getBuiltinModule("node:path");
export const url = (): typeof import("node:url") => process.getBuiltinModule("node:url");
