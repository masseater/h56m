import { fileURLToPath } from "node:url";

/** @hime5 h56m.presets.betterleaks Installed path of the upstream Betterleaks rule file that h56m presets extend. */
export const betterleaks: string = fileURLToPath(
  import.meta.resolve("@r_masseater/h56m/presets/upstream/betterleaks.toml"),
);
