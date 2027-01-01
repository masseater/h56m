import { Schema } from "effect";

import { CONFIDENCES } from "#/rule.ts";

/** @hime5 h56m.finding.finding-schema */
export const FindingSchema = Schema.Struct({
  rule: Schema.String,
  description: Schema.String,
  confidence: Schema.Literals(CONFIDENCES),
  path: Schema.String,
  line: Schema.Int,
  column: Schema.Int,
  endLine: Schema.Int,
  endColumn: Schema.Int,
  excerpt: Schema.String,
  secret: Schema.RedactedFromValue(Schema.String),
  digest: Schema.String,
  commit: Schema.optionalKey(Schema.String),
  encoded: Schema.Boolean,
});

export type Finding = typeof FindingSchema.Type;
