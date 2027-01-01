import type { defineLinter } from "@r_masseater/vpa-lintframe";
import type { checkNative } from "@r_masseater/vpa-lintframe/addon";
import type { Effect } from "effect";

import type { Detector } from "#/detector/index.ts";
import type { H56mError } from "#/errors.ts";
import type { H56mRule } from "#/rule.ts";
import type { Secret } from "#/secret.ts";
import type { OwnSchema } from "#/settings.ts";
import type { ToolError, ToolServices } from "#/tool.ts";

/** @internal */
export type NativeChecks = Parameters<ReturnType<typeof checkNative>>[0];

/** @internal */
export type FrameLint = Parameters<
  typeof defineLinter<H56mRule, typeof OwnSchema.fields>
>[0]["lint"];

/**
 * @hime5 h56m.lint.linted
 * @internal
 */
export type Linted = Effect.Success<ReturnType<FrameLint>>;

/**
 * @hime5 h56m.place.place
 * @internal
 */
export interface Place {
  readonly secrets: (
    detector: Detector,
    paths: readonly string[],
  ) => Effect.Effect<readonly Secret[], H56mError>;
  readonly native: (
    rules: NativeChecks,
    paths: readonly string[],
  ) => Effect.Effect<Linted, ToolError, ToolServices>;
}
