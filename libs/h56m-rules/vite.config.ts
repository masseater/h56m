import { library } from "@r_masseater/msch/library";
import { LOCKED } from "@r_masseater/msch/locked-inputs";
import { defineConfig } from "vite-plus";

export default defineConfig({
  pack: await library({ directory: import.meta.dirname }),
  test: {
    include: ["src/**/*.test.ts"],
    pool: "threads",
    testTimeout: 120_000,
  },
  run: {
    tasks: {
      build: { command: "vp pack", cache: LOCKED },
      test: {
        command: "vp test run",
        dependsOn: ["build", { task: "native", from: "dependencies" }],
        cache: LOCKED,
      },
    },
  },
});
