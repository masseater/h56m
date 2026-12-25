import type { definePlugin, h56m } from "@r_masseater/h56m";
import { Array as Arr, Record as Rec, pipe } from "effect";

import { betterleaks } from "#/betterleaks.ts";
import { practices } from "#/practices.ts";

type H56mSettings = ReturnType<typeof h56m>["settings"]["Type"];

type Plugin = ReturnType<typeof definePlugin>;

export { betterleaks } from "#/betterleaks.ts";

export { practices } from "#/practices.ts";

const idsIn = ([name, { rules }]: readonly [string, Plugin]): readonly string[] =>
  pipe(
    Rec.keys(rules),
    Arr.map((id) => `${name}/${id}`),
  );

export const recommended = (): H56mSettings => {
  const plugins = { betterleaks: betterleaks(), practices: practices() };
  return {
    plugins,
    rules: pipe(
      Rec.toEntries(plugins),
      Arr.flatMap(idsIn),
      Rec.fromIterableWith((id): readonly [string, "error"] => [id, "error"]),
    ),
  };
};
