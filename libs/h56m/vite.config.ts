import { addonTest, addonTasks } from "@r_masseater/msch/addon-tasks";
import { library } from "@r_masseater/msch/library";
import { lockedCache } from "@r_masseater/msch/locked-inputs";
import { defineConfig } from "vite-plus";

export default defineConfig({
  msch: { oracles: true },
  run: {
    tasks: {
      verify: { command: [], dependsOn: ["build"] },
      ...(await addonTasks({
        directory: import.meta.dirname,
        command: "build-addon",
        crate: "h56m",
        release: true,
      })),
      "blood-test": {
        command: "blood pkg fetch && blood test",
        cwd: "native/blood",
        dependsOn: ["native"],
        cache: lockedCache(),
      },
      native: {
        command: "build-addon --crate native/blood/package.blood --profile dev",
        cache: { ...lockedCache(), output: ["native/*.node"] },
      },
      "native:release": {
        command: "build-addon --crate native/blood/package.blood --profile release",
        cache: { ...lockedCache(), output: ["native/release/*.node"] },
      },
      test: { ...addonTest(), dependsOn: [...addonTest().dependsOn, "blood-test"] },
    },
  },
  pack: await library({ directory: import.meta.dirname }),
  test: {
    include: ["src/**/*.test.ts"],
    pool: "threads",
    testTimeout: 600_000,
  },
});
