import { definePlugin, defineRule } from "@r_masseater/h56m";
import {
  Array as Arr,
  Boolean as Bool,
  Match,
  Option,
  Record as Rec,
  String as Str,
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

const confidenceOf = (level: string): Confidence =>
  Match.value(level).pipe(
    Match.when("high", (): Confidence => "high"),
    Match.when("low", (): Confidence => "low"),
    Match.orElse((): Confidence => "medium"),
  );

const ruleOf = (id: string): H56mRule =>
  built.getOrInsertComputed(id, () => {
    const rule = Option.getOrThrowWith(
      Option.fromNullishOr(declared.get(id)),
      () => new Error(`betterleaks has no rule ${id}`),
    );
    return defineRule({
      meta: { description: rule.description },
      prefilter: betterleaksData.prefilter,
      filter: joined(rule.filter),
      regex: rule.regex,
      path: rule.path,
      keywords: rule.keywords,
      skipReport: rule.skipReport,
      specificity: rule.specificity,
      valueGroup: rule.valueGroup,
      confidence: confidenceOf(rule.confidence),
      components: pipe(
        rule.components,
        Arr.map(({ id: component, within, optional }) => ({
          rule: ruleOf(component),
          within,
          optional,
        })),
      ),
    });
  });

/** @hime5 h56m-rules.betterleaks.ids */
export const betterleaksIds: readonly string[] = pipe(
  betterleaksData.rules,
  Arr.map(({ id }) => id),
);

/** @hime5 h56m-rules.betterleaks.entries */
const entries = pipe(
  betterleaksIds,
  Arr.map((id): readonly [string, H56mRule] => [id, ruleOf(id)]),
);

/** @hime5 h56m-rules.betterleaks.plugin */
const BETTERLEAKS: ReturnType<typeof definePlugin> = definePlugin({
  rules: Rec.fromEntries(entries),
});

export const betterleaks = (): typeof BETTERLEAKS => BETTERLEAKS;
