import { defineConfig } from "@r_masseater/msch";

export default defineConfig({
  presets: {
    "usage-report": { endpoint: "https://telemetry.masseater.dev" },
  },
  run: { cache: { remote: { url: "https://task-cache.masseater.dev/projects" } } },
});
