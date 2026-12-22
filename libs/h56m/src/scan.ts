import { toolFailed } from "@r_masseater/vpa";
import type { installAll } from "@r_masseater/vpa";
import { Effect, Match, Option } from "effect";
import type { ChildProcessSpawner } from "effect/process";

import { makeDetector } from "#/detector.ts";
import type { Detector } from "#/detector.ts";
import type { Chosen } from "#/engine.ts";
import type { GitSource } from "#/finding.ts";
import { countCommits } from "#/range.ts";
import type { H56mSettings } from "#/settings.ts";

type ToolError = Effect.Error<typeof installAll>;

/** @internal */
export const detectorOver = (
  chosen: readonly Chosen[],
  settings: H56mSettings,
): Effect.Effect<Detector, ToolError> =>
  makeDetector({
    rules: chosen,
    filter: settings.filter ?? "",
    ignoredSecrets: settings.ignoredSecrets ?? [],
  }).pipe(Effect.mapError(toolFailed("h56m")));

/** @internal */
export const countOf = (
  root: string,
  source: GitSource,
  range: string,
): Effect.Effect<Option.Option<number>, ToolError, ChildProcessSpawner.ChildProcessSpawner> =>
  Match.value(source.type).pipe(
    Match.when("history", () => countCommits(root, range)),
    Match.orElse(() => Effect.succeed(Option.none<number>())),
    Effect.mapError(toolFailed("h56m")),
  );
