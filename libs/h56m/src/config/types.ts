import { Schema } from "effect";

/** A secret rule in the Betterleaks format: what to match and how to tell a real secret. */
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
  readonly confidence?: "low" | "medium" | "high";
}

/** A rule set to build on, with the rules of it to turn off. */
export interface H56mExtend {
  readonly path?: string;
  readonly disabledRules?: readonly string[];
}

/** Settings of the secret scanner: base rules, extra rules, a filter and secrets to ignore. */
export interface H56mConfig {
  readonly extend?: H56mExtend;
  readonly filter?: string;
  readonly rules?: readonly H56mRule[];
  readonly ignoredSecrets?: readonly string[];
}

/** Scanner settings with the tuning the native scanner accepts. */
export interface DetectorConfig extends H56mConfig {
  readonly maxDecodeDepth?: number;
  readonly prefilter?: string;
}

/** Shape of a leaked secret the scanner reports. */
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

/** A leaked secret with its rule, confidence and where it was found. */
export type Finding = typeof FindingSchema.Type;

/** Which part of a repository to scan: history since some bases, staged changes or one commit. */
export type GitSource =
  | { readonly type: "history"; readonly bases?: readonly string[]; readonly head: string }
  | { readonly type: "staged" }
  | { readonly type: "snapshot"; readonly revision: string };
