import type { checkNative } from "@r_masseater/vpa-lintframe/addon";
import type { Effect } from "effect";

import type { Detector, Finding as Secret } from "#/detector/index.ts";
import type { H56mError } from "#/errors.ts";
import type { Finding, ToolError, ToolServices } from "#/tool.ts";

/** @internal */
export type NativeChecks = Parameters<ReturnType<typeof checkNative>>[0];

/** @hime5 h56m.place.native-found */
interface NativeFound {
  readonly findings: readonly Finding[];
  readonly reads?: Readonly<Record<string, readonly string[]>>;
}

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
  ) => Effect.Effect<NativeFound, ToolError, ToolServices>;
}
