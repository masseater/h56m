import { addonTasks } from "@masseater.dev/lint-host/vite";
import { otlp } from "@r_masseater/masseater-utils/vitest-otlp";
import { DERIVATION_READS, cargoInputs } from "@r_masseater/msch/cargo-inputs";
import { library } from "@r_masseater/msch/library";
import { LOCKED } from "@r_masseater/msch/locked-inputs";
import { defineConfig } from "vite-plus";

const CARGO_INPUTS = await cargoInputs({ directory: import.meta.dirname });

export default defineConfig({
  run: {
    tasks: {
      verify: { command: [], dependsOn: ["cargo", "build"] },
      ...addonTasks({
        command: "node bin/build-native.ts",
        crate: "h56m",
        release: true,
        inputs: CARGO_INPUTS,
        locked: [...LOCKED.input, ...DERIVATION_READS],
      }),
    },
  },
  pack: await library({ directory: import.meta.dirname }),
  plugins: [otlp()],
  test: {
    include: ["src/**/*.test.ts"],
    testTimeout: 120_000,
  },
});
