import { fileURLToPath } from "node:url";

/**
 * Installed path of the upstream Betterleaks rule file that h56m presets extend.
 * @hime5 h56m.presets.betterleaks
 */
export const betterleaks: string = fileURLToPath(
  import.meta.resolve("@r_masseater/h56m/presets/upstream/betterleaks.toml"),
);
