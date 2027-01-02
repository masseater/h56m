import { addonTest, addonTasks } from "@r_masseater/msch/addon-tasks";
import { library } from "@r_masseater/msch/library";
import { defineConfig } from "vite-plus";

export default defineConfig({
  presets: {
    oracles: true,
  },
  run: {
    tasks: {
      ...(await addonTasks({
        directory: import.meta.dirname,
        command: "build-addon",
        release: true,
      })),
      test: addonTest(),
    },
  },
  pack: await library({ directory: import.meta.dirname }),
  test: {
    include: ["src/**/*.test.ts"],
    pool: "threads",
    testTimeout: 600_000,
  },
});
