import tse from "@tse-lang/vite-plugin";
import { defineConfig } from "vite-plus";

export default defineConfig({
  plugins: [tse()],
  test: {
    include: ["tests/**/*.test.ts"],
  },
});
