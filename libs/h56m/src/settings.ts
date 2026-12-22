import type { defineLinter } from "@r_masseater/vpa-lintframe";
import { Schema } from "effect";

import type { H56mRule } from "#/rule.ts";

/** @hime5 h56m.settings.own-schema */
export const OwnSchema = Schema.Struct({
  filter: Schema.optionalKey(Schema.String),
  ignoredSecrets: Schema.String.pipe(Schema.Array, Schema.optionalKey),
});

export type Own = typeof OwnSchema.Type;

type Frame = ReturnType<typeof defineLinter<H56mRule, typeof OwnSchema.fields>>;

export type Plugin = Parameters<Frame["definePlugin"]>[0];

export type H56mSettings = Frame["settings"]["Type"];

declare module "vite" {
  interface UserConfig {
    readonly h56m?: H56mSettings;
  }
}
