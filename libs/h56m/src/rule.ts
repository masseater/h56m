import type { defineLinter } from "@r_masseater/vpa-lintframe";

type RuleMeta = Parameters<ReturnType<typeof defineLinter>["defineRule"]>[0];

/** @hime5 h56m.rule.confidences */
export const CONFIDENCES = ["low", "medium", "high"] as const;

export type Confidence = (typeof CONFIDENCES)[number];

/** @hime5 h56m.rule.component */
export interface Component {
  readonly rule: H56mRule;
  readonly within?: string;
  readonly optional?: boolean;
}

/** @hime5 h56m.rule.h56m-rule */
export interface H56mRule extends RuleMeta {
  readonly regex?: string;
  readonly path?: string;
  readonly keywords?: readonly string[];
  readonly valueGroup?: number;
  readonly specificity?: number;
  readonly skipReport?: boolean;
  readonly filter?: string;
  readonly prefilter?: string;
  readonly confidence?: Confidence;
  readonly components?: readonly Component[];
}
