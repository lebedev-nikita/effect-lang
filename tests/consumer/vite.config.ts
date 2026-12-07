import effectLang from "@effect-lang/vite-plugin";
import { defineConfig } from "vite";

export default defineConfig({
  plugins: [effectLang()],
  build: { ssr: "src/index.ts", outDir: "dist", target: "node22" },
});
