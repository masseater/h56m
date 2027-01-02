import { Array as Arr, Number as Num, Struct, pipe } from "effect";

import type { EngineComponent, EngineRule } from "#/native.ts";
import type { Component, H56mRule } from "#/rule.ts";

/** @hime5 h56m.engine.chosen */
export interface Chosen {
  readonly id: string;
  readonly rule: H56mRule;
}

/** @hime5 h56m.engine.required-rule */
const REQUIRED_RULE = 0;

/** @hime5 h56m.engine.ids-of */
type IdsOf = (rule: H56mRule, name: string) => readonly string[];

const componentsOf =
  (idsOf: IdsOf, owner: string) =>
  ({ rule, optional = false, ...rest }: Component, at: number): readonly EngineComponent[] => {
    const name = `${owner} component ${String(Num.increment(at))}`;
    return pipe(
      idsOf(rule, name),
      Arr.map((id, index) => ({ ...rest, id, optional: optional || index > REQUIRED_RULE })),
    );
  };

const engineRuleOf =
  (idsOf: IdsOf) =>
  ({ id, rule }: Chosen): EngineRule => ({
    ...Struct.omit(rule, ["meta", "options", "components"]),
    id,
    description: rule.meta.description,
    components: pipe(rule.components ?? [], Arr.flatMap(componentsOf(idsOf, id))),
  });

/** @internal */
export const engineRulesOf = (chosen: readonly Chosen[]): readonly EngineRule[] => {
  const ids = new Map<H56mRule, readonly string[]>();
  for (const { id, rule } of chosen) {
    ids.set(rule, [...(ids.get(rule) ?? []), id]);
  }
  const named = new Set(ids.keys());
  const idsOf: IdsOf = (rule, name) => ids.getOrInsertComputed(rule, () => [name]);
  const rules = pipe(chosen, Arr.map(engineRuleOf(idsOf)));
  for (const [rule, [id = ""]] of ids) {
    if (!named.has(rule)) {
      rules.push({ ...engineRuleOf(idsOf)({ id, rule }), skipReport: true });
    }
  }
  return rules;
};
