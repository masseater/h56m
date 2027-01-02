import { library } from "@r_masseater/msch/library";
import { lockedCache } from "@r_masseater/msch/locked-inputs";
import { defineConfig } from "vite-plus";

export default defineConfig({
  presets: {
    oracles: true,
  },
  pack: await library({ directory: import.meta.dirname }),
  test: {
    include: ["src/**/*.test.ts"],
    pool: "threads",
    testTimeout: 600_000,
  },
  run: {
    tasks: {
      build: { command: "vp pack", cache: lockedCache() },
      test: {
        command: "vp test run",
        dependsOn: ["@r_masseater/h56m#native"],
        cache: lockedCache(),
      },
    },
  },
});
