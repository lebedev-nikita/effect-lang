import tse from "@tse-lang/vite-plugin";
import { defineConfig } from "vite-plus";

export default defineConfig({
  plugins: [tse()],
  pack: {
    entry: ["src/index.ts"],
    plugins: [tse()],
    dts: false,
    sourcemap: true,
  },
});
