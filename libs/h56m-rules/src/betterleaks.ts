import type { definePlugin, defineRule } from "@r_masseater/h56m";
import {
  Array as Arr,
  Boolean as Bool,
  Option,
  Record as Rec,
  String as Str,
  Struct,
  pipe,
} from "effect";

import betterleaksData from "./upstream/betterleaks.json" with { type: "json" };

type Confidence = NonNullable<Parameters<typeof defineRule>[0]["confidence"]>;

type H56mRule = Parameters<typeof defineRule>[0];

const joined = (own: string): string =>
  Bool.match(Str.isEmpty(own), {
    onTrue: () => betterleaksData.filter,
    onFalse: () => `(\n${betterleaksData.filter}\n) || (\n${own}\n)`,
  });

const isConfidence = (level: string): level is Confidence => Str.isNonEmpty(level);

/** @hime5 h56m-rules.betterleaks.parts */
const parts: Readonly<Record<string, H56mRule>> = Rec.fromIterableWith(
  betterleaksData.rules,
  (rule) => {
    const { id, description, filter, confidence, ...fields } = Struct.omit(rule, ["components"]);
    return [
      id,
      {
        ...fields,
        meta: { description },
        prefilter: betterleaksData.prefilter,
        filter: joined(filter),
        confidence: pipe(
          confidence,
          Option.liftPredicate(isConfidence),
          Option.getOrThrowWith(() => new Error(`betterleaks gives no confidence to ${id}`)),
        ),
      },
    ];
  },
);

const partOf = (id: string): H56mRule =>
  Option.getOrThrowWith(Rec.get(parts, id), () => new Error(`betterleaks has no rule ${id}`));

/** @hime5 h56m-rules.betterleaks.plugin */
const BETTERLEAKS: ReturnType<typeof definePlugin> = {
  rules: Rec.fromIterableWith(betterleaksData.rules, ({ id, components }) => [
    id,
    Arr.match(components, {
      onEmpty: () => partOf(id),
      onNonEmpty: (needed) => ({
        ...partOf(id),
        components: pipe(
          needed,
          Arr.map(({ id: component, within, optional }) => ({
            rule: partOf(component),
            within,
            optional,
          })),
        ),
      }),
    }),
  ]),
};

export const betterleaks = (): typeof BETTERLEAKS => BETTERLEAKS;
