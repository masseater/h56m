import { Schema } from "effect";

/** @hime5 h56m.finding.finding-schema */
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

/** @hime5 h56m.finding.git-source */
export type GitSource =
  | { readonly type: "history"; readonly bases?: readonly string[]; readonly head: string }
  | { readonly type: "staged" }
  | { readonly type: "snapshot"; readonly revision: string };
