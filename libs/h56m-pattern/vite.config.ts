import { cargoInputs } from "@r_masseater/msch/cargo-inputs";
import { defineConfig } from "vite-plus";

export default defineConfig({
  run: {
    tasks: {
      "cargo-test": {
        command: "cargo nextest run -p h56m-pattern --release --locked",
        cache: { input: [...(await cargoInputs({ directory: import.meta.dirname }))], output: [] },
      },
    },
  },
});
