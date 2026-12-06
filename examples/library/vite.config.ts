import effectLang from "@effect-lang/vite-plugin";
import { defineConfig } from "vite-plus";

export default defineConfig({
  plugins: [effectLang()],
  pack: {
    entry: ["src/index.ts"],
    plugins: [effectLang()],
    dts: false,
    sourcemap: true,
  },
});
