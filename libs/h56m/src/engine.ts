import { Array as Arr, Option, Struct, pipe } from "effect";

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

/** @hime5 h56m.engine.engine-rules */
export interface EngineRules {
  readonly rules: readonly EngineRule[];
  readonly prefilter: string;
}

/** @hime5 h56m.engine.none */
const NONE = 0;

/** @hime5 h56m.engine.and */
const AND = " && ";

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
  "filter",
  "skipReport",
  "specificity",
  "valueGroup",
  "confidence",
] as const;

/** @hime5 h56m.engine.component-defaults */
const COMPONENT_DEFAULTS = { within: "", optional: false } as const;

const componentOf =
  (componentIds: readonly string[]) =>
  (component: Component, index: number): EngineComponent => ({
    ...COMPONENT_DEFAULTS,
    ...Struct.pick(component, ["within", "optional"]),
    id: componentIds[index] ?? "",
  });

const engineRuleOf = (id: string, rule: H56mRule, componentIds: readonly string[]): EngineRule => ({
  ...RULE_DEFAULTS,
  ...Struct.pick(rule, RULE_KEYS),
  id,
  description: rule.meta.description,
  components: pipe(rule.components ?? [], Arr.map(componentOf(componentIds))),
});

const prefilterOf = (rules: readonly H56mRule[]): string =>
  pipe(
    rules,
    Arr.map(({ prefilter }) => Option.fromUndefinedOr(prefilter)),
    Option.all,
    Option.map(Arr.dedupe),
    Option.map(Arr.map((expression) => `(${expression})`)),
    Option.map(Arr.join(AND)),
    Option.getOrElse(() => ""),
  );

/** @internal */
export const engineRulesOf = (chosen: readonly Chosen[]): EngineRules => {
  const ids = new Map<H56mRule, string>();
  const emitted = new Set<string>();
  const out: EngineRule[] = [];
  for (const { id, rule } of chosen) {
    ids.set(rule, id);
  }
  const visit = (rule: H56mRule): string => {
    const id = ids.getOrInsertComputed(rule, () => `component-${String(ids.size)}`);
    if (emitted.has(id)) {
      return id;
    }
    emitted.add(id);
    const componentIds = pipe(
      rule.components ?? [],
      Arr.map((component) => visit(component.rule)),
    );
    out.push(engineRuleOf(id, rule, componentIds));
    return id;
  };
  for (const { rule } of chosen) {
    visit(rule);
  }
  return {
    rules: out,
    prefilter: prefilterOf(
      pipe(
        chosen,
        Arr.map(({ rule }) => rule),
      ),
    ),
  };
};
