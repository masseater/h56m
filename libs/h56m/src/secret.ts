import { Schema } from "effect";

/** @hime5 h56m.secret.secret-schema */
export const SecretSchema = Schema.Struct({
  rule: Schema.String,
  description: Schema.String,
  confidence: Schema.Literals(["low", "medium", "high"]),
  path: Schema.String,
  line: Schema.Int,
  column: Schema.Int,
  endLine: Schema.Int,
  endColumn: Schema.Int,
  excerpt: Schema.String,
  secret: Schema.RedactedFromValue(Schema.String),
  commit: Schema.optionalKey(Schema.String),
  encoded: Schema.Boolean,
});

export type Secret = typeof SecretSchema.Type;
