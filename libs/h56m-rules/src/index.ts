import type { H56mSettings } from "@r_masseater/h56m";
import { Array as Arr, Record as Rec, pipe } from "effect";

import { betterleaks, betterleaksIds } from "#/betterleaks.ts";

export { betterleaks } from "#/betterleaks.ts";

/** @hime5 h56m-rules.index.plugin-name */
const PLUGIN = "betterleaks";

export const recommended = (): H56mSettings => ({
  plugins: { [PLUGIN]: betterleaks },
  rules: Rec.fromEntries(
    pipe(
      betterleaksIds,
      Arr.map((id): readonly [string, "error"] => [`${PLUGIN}/${id}`, "error"]),
    ),
  ),
});
