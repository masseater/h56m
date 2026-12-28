import { defineConfig } from "@r_masseater/msch";

export default defineConfig({
  msch: { usage: { endpoint: "https://telemetry.masseater.dev" } },
  fallow: { production: true },
  dependencies: {
    "anomalyco/blood": {
      version: "0.0.25",
      assets: {
        "linux-x64": "blood-{version}-linux-x86_64.tar.gz",
        "linux-arm64": "blood-{version}-linux-arm64.tar.gz",
        "darwin-arm64": "blood-{version}-macos-arm64.tar.gz",
        "win32-x64": "blood-{version}-windows-x86_64.zip",
      },
    },
  },
  run: { cache: { remote: { url: "https://task-cache.masseater.dev/projects" } } },
  skills: {
    "Effect-TS/skills": {
      commit: "155c50c911f9c99c294ef8a4461981c5bbe6453e",
      root: "skills",
      skills: ["effect-ts"],
    },
  },
});
