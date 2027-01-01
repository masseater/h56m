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

type Declared = (typeof betterleaksData.rules)[number];

/** @hime5 h56m-rules.betterleaks.declared */
const declared: ReadonlyMap<string, Declared> = new Map(
  pipe(
    betterleaksData.rules,
    Arr.map((rule): readonly [string, Declared] => [rule.id, rule]),
  ),
);

/** @hime5 h56m-rules.betterleaks.built */
const built = new Map<string, H56mRule>();

const joined = (own: string): string =>
  Bool.match(Str.isEmpty(own), {
    onTrue: () => betterleaksData.filter,
    onFalse: () => `(\n${betterleaksData.filter}\n) || (\n${own}\n)`,
  });

const isConfidence = (level: string): level is Confidence => Str.isNonEmpty(level);

const ruleOf = (id: string): H56mRule =>
  built.getOrInsertComputed(id, (): H56mRule => {
    const rule = Option.getOrThrowWith(
      Option.fromNullishOr(declared.get(id)),
      () => new Error(`betterleaks has no rule ${id}`),
    );
    const { description, filter, confidence, components, ...fields } = Struct.omit(rule, ["id"]);
    return {
      ...fields,
      meta: { description },
      prefilter: betterleaksData.prefilter,
      filter: joined(filter),
      confidence: pipe(
        confidence,
        Option.liftPredicate(isConfidence),
        Option.getOrThrowWith(() => new Error(`betterleaks gives no confidence to ${id}`)),
      ),
      components: pipe(
        components,
        Arr.map(({ id: component, within, optional }) => ({
          rule: ruleOf(component),
          within,
          optional,
        })),
      ),
    };
  });

/** @hime5 h56m-rules.betterleaks.entries */
const entries = pipe(
  betterleaksData.rules,
  Arr.map(({ id }): readonly [string, H56mRule] => [id, ruleOf(id)]),
);

/** @hime5 h56m-rules.betterleaks.plugin */
const BETTERLEAKS: ReturnType<typeof definePlugin> = { rules: Rec.fromEntries(entries) };

export const betterleaks = (): typeof BETTERLEAKS => BETTERLEAKS;
