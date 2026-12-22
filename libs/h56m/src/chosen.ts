import type { defineLinter } from "@r_masseater/vpa-lintframe";
import { Array as Arr, Option, Predicate, Record as Rec, pipe } from "effect";

import type { Chosen } from "#/engine.ts";
import type { H56mRule } from "#/rule.ts";
import type { H56mSettings, Plugin } from "#/settings.ts";

type NativePlugin = ReturnType<ReturnType<typeof defineLinter>["nativePlugin"]>;

/** @hime5 h56m.chosen.separator */
const SEPARATOR = "/";

/** @internal */
export const layersOf = (settings: H56mSettings): readonly H56mSettings[] => [
  ...pipe(settings.extends ?? [], Arr.flatMap(layersOf)),
  settings,
];

const isDeclared = (plugin: NativePlugin | Plugin): plugin is Plugin =>
  Predicate.hasProperty(plugin, "rules");

const rulesOfPlugin = (plugin: NativePlugin | Plugin): Readonly<Record<string, H56mRule>> =>
  pipe(
    Option.liftPredicate(plugin, isDeclared),
    Option.map(({ rules }) => rules),
    Option.getOrElse((): Readonly<Record<string, H56mRule>> => ({})),
  );

const pluginRulesOf = (layers: readonly H56mSettings[]): Readonly<Record<string, H56mRule>> =>
  pipe(
    layers,
    Arr.flatMap((layer) => Rec.toEntries(layer.plugins ?? {})),
    Arr.flatMap(([name, plugin]) =>
      pipe(
        Rec.toEntries(rulesOfPlugin(plugin)),
        Arr.map(([rule, found]): readonly [string, H56mRule] => [
          `${name}${SEPARATOR}${rule}`,
          found,
        ]),
      ),
    ),
    Rec.fromEntries,
  );

const enabledIdsOf = (layers: readonly H56mSettings[]): readonly string[] => {
  const status = new Map<string, boolean>();
  for (const layer of layers) {
    for (const [id, entry] of Rec.toEntries(layer.rules ?? {})) {
      status.set(id, entry !== "off");
    }
  }
  const written = pipe(
    layers,
    Arr.flatMap((layer) => layer.overrides ?? []),
    Arr.flatMap(({ rules }) => Rec.toEntries(rules)),
    Arr.filter(([, entry]) => entry !== "off"),
    Arr.map(([id]) => id),
  );
  return pipe(
    Arr.fromIterable(status),
    Arr.filter(([, on]) => on),
    Arr.map(([id]) => id),
    Arr.appendAll(written),
    Arr.dedupe,
  );
};

/** @internal */
export const chosenOf = (settings: H56mSettings): readonly Chosen[] => {
  const layers = layersOf(settings);
  const rules = pluginRulesOf(layers);
  return pipe(
    enabledIdsOf(layers),
    Arr.flatMap((id) =>
      pipe(
        Rec.get(rules, id),
        Option.map((rule): Chosen => ({ id, rule })),
        Option.toArray,
      ),
    ),
  );
};

/** @internal */
export const ignoresOf = (settings: H56mSettings): readonly string[] =>
  pipe(
    layersOf(settings),
    Arr.flatMap((layer) => layer.ignores ?? []),
  );
