import { Array as Arr, Struct, pipe } from "effect";

import type { Component, H56mRule } from "#/rule.ts";

/** @hime5 h56m.engine.engine-component */
export interface EngineComponent {
  readonly id: string;
  readonly within: string;
  readonly optional: boolean;
}

/** @hime5 h56m.engine.engine-rule */
export interface EngineRule {
  readonly id: string;
  readonly description: string;
  readonly regex: string;
  readonly path: string;
  readonly keywords: readonly string[];
  readonly prefilter?: string;
  readonly filter: string;
  readonly skipReport: boolean;
  readonly specificity: number;
  readonly valueGroup: number;
  readonly confidence: string;
  readonly components: readonly EngineComponent[];
}

/** @hime5 h56m.engine.engine-config */
export interface EngineConfig {
  readonly rules: readonly EngineRule[];
  readonly prefilter?: string;
  readonly filter?: string;
  readonly maxDecodeDepth?: number;
  readonly ignoredSecrets?: readonly string[];
}

/** @hime5 h56m.engine.chosen */
export interface Chosen {
  readonly id: string;
  readonly rule: H56mRule;
}

/** @hime5 h56m.engine.none */
const NONE = 0;

/** @hime5 h56m.engine.rule-defaults */
const RULE_DEFAULTS = {
  regex: "",
  path: "",
  keywords: [],
  filter: "",
  skipReport: false,
  specificity: NONE,
  valueGroup: NONE,
  confidence: "",
} as const;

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

/** @hime5 h56m.engine.component-defaults */
const COMPONENT_DEFAULTS = { within: "", optional: false } as const;

/** @hime5 h56m.engine.ids-of */
type IdsOf = (rule: H56mRule) => readonly string[];

const componentsOf =
  (idsOf: IdsOf) =>
  (component: Component): readonly EngineComponent[] => {
    const { within, optional } = { ...COMPONENT_DEFAULTS, ...component };
    return pipe(
      idsOf(component.rule),
      Arr.map((id, index) => ({ id, within, optional: optional || index > NONE })),
    );
  };

const engineRuleOf =
  (idsOf: IdsOf) =>
  ({ id, rule }: Chosen): EngineRule => ({
    ...RULE_DEFAULTS,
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
