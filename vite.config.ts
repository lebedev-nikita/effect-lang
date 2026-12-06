import effectLang from "@effect-lang/vite-plugin";
import { defineConfig } from "vite-plus";

export default defineConfig({
  plugins: [effectLang()],
  test: {
    include: ["tests/**/*.test.ts"],
  },
});
