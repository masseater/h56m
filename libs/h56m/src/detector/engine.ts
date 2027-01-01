import { Array as Arr, Struct, pipe } from "effect";

import type { EngineComponent, EngineRule } from "#/native.ts";
import type { Component, H56mRule } from "#/rule.ts";

/** @hime5 h56m.engine.chosen */
export interface Chosen {
  readonly id: string;
  readonly rule: H56mRule;
}

/** @hime5 h56m.engine.first */
const FIRST = 0;

/** @hime5 h56m.engine.rule-keys */
const RULE_KEYS = [
  "regex",
  "path",
  "keywords",
  "prefilter",
  "filter",
  "skipReport",
  "specificity",
  "valueGroup",
  "confidence",
] as const;

/** @hime5 h56m.engine.ids-of */
type IdsOf = (rule: H56mRule) => readonly string[];

const componentsOf =
  (idsOf: IdsOf) =>
  ({ rule, optional = false, ...rest }: Component): readonly EngineComponent[] =>
    pipe(
      idsOf(rule),
      Arr.map((id, index) => ({ ...rest, id, optional: optional || index > FIRST })),
    );

const engineRuleOf =
  (idsOf: IdsOf) =>
  ({ id, rule }: Chosen): EngineRule => ({
    ...Struct.pick(rule, RULE_KEYS),
    id,
    description: rule.meta.description,
    components: pipe(rule.components ?? [], Arr.flatMap(componentsOf(idsOf))),
  });

/** @internal */
export const engineRulesOf = (chosen: readonly Chosen[]): readonly EngineRule[] => {
  const ids = new Map<H56mRule, readonly string[]>();
  for (const { id, rule } of chosen) {
    ids.set(rule, [...(ids.get(rule) ?? []), id]);
  }
  const named = new Set(ids.keys());
  const idsOf = (rule: H56mRule): readonly string[] =>
    ids.getOrInsertComputed(rule, () => [`component-${String(ids.size)}`]);
  const rules = pipe(chosen, Arr.map(engineRuleOf(idsOf)));
  for (const [rule, [id = ""]] of ids) {
    if (!named.has(rule)) {
      rules.push({ ...engineRuleOf(idsOf)({ id, rule }), skipReport: true });
    }
  }
  return rules;
};
