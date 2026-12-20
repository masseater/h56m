import type { LintSettings } from "@r_masseater/vpa-lintframe";
import { Schema } from "effect";

import type { H56mRule } from "#/rule.ts";

/** @hime5 h56m.settings.own-schema */
export const OwnSchema = Schema.Struct({
  filter: Schema.optionalKey(Schema.String),
  ignoredSecrets: Schema.String.pipe(Schema.Array, Schema.optionalKey),
});

export type Own = typeof OwnSchema.Type;

/** @hime5 h56m.settings.h56m-settings */
export type H56mSettings = LintSettings<H56mRule, Own>;

declare module "vite" {
  interface UserConfig {
    readonly h56m?: H56mSettings;
  }
}
