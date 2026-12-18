import { Schema } from "effect";

/**
 * @hime5 h56m.types.confidence
 * @hime5-distinct how sure a rule is that its match is a secret, which is not how severe a finding is
 */
export type Confidence = "low" | "medium" | "high";

/** @hime5 h56m.types.h56m-rule */
export interface H56mRule {
  readonly id: string;
  readonly description?: string;
  readonly keywords?: readonly string[];
  readonly regex?: string;
  readonly path?: string;
  readonly valueGroup?: number;
  readonly specificity?: number;
  readonly tags?: readonly string[];
  readonly skipReport?: boolean;
  readonly filter?: string;
  readonly confidence?: Confidence;
}

/** @hime5 h56m.types.h56m-extend */
export interface H56mExtend {
  readonly path?: string;
  readonly disabledRules?: readonly string[];
}

/** @hime5 h56m.types.h56m-config */
export interface H56mConfig {
  readonly extend?: H56mExtend;
  readonly filter?: string;
  readonly rules?: readonly H56mRule[];
  readonly ignoredSecrets?: readonly string[];
}

/** @hime5 h56m.types.detector-config */
export interface DetectorConfig extends H56mConfig {
  readonly maxDecodeDepth?: number;
  readonly prefilter?: string;
}

/** @hime5 h56m.config.finding-schema */
export const FindingSchema = Schema.Struct({
  rule: Schema.String,
  description: Schema.String,
  confidence: Schema.Literals(["low", "medium", "high"]),
  path: Schema.String,
  line: Schema.Int,
  column: Schema.Int,
  endLine: Schema.Int,
  endColumn: Schema.Int,
  secret: Schema.String,
  digest: Schema.String,
  commit: Schema.optionalKey(Schema.String),
  encoded: Schema.Boolean,
});

export type Finding = typeof FindingSchema.Type;

/** @hime5 h56m.types.git-source */
export type GitSource =
  | { readonly type: "history"; readonly bases?: readonly string[]; readonly head: string }
  | { readonly type: "staged" }
  | { readonly type: "snapshot"; readonly revision: string };
