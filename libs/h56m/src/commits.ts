import { toolFailed } from "@r_masseater/vpa";
import type { mergeOutcomes, defineTool, installAll } from "@r_masseater/vpa";
import { Array as Arr, Effect, Option, pipe } from "effect";

import { chosenOf } from "#/chosen.ts";
import type { GitSource } from "#/finding.ts";
import { findingOf, restrictedTo } from "#/kept.ts";
import { linter } from "#/linter.ts";
import { DEFAULT_RANGE, lacksHistory, sourceOf } from "#/range.ts";
import { countOf, detectorOver } from "#/scan.ts";
import type { H56mSettings } from "#/settings.ts";

type Outcome = ReturnType<typeof mergeOutcomes>;

type ToolContext<Given> = Parameters<
  NonNullable<Parameters<typeof defineTool<string, Given, unknown>>[0]["check"]>
>[0];

type ToolError = Effect.Error<typeof installAll>;

type ToolServices = Effect.Services<
  ReturnType<NonNullable<Parameters<typeof defineTool>[0]["check"]>>
>;

const scanned = (
  context: ToolContext<H56mSettings>,
  source: GitSource,
): Effect.Effect<Outcome, ToolError, ToolServices> =>
  Effect.gen(function* scan() {
    yield* linter.resolve({ root: context.root, settings: context.settings, file: "" });
    const chosen = chosenOf(context.settings);
    const detector = yield* detectorOver(chosen, context.settings);
    const found = yield* detector
      .scanGit({ root: context.root, source })
      .pipe(Effect.mapError(toolFailed("h56m")));
    const kept = yield* restrictedTo(context, found);
    return { findings: pipe(kept, Arr.map(findingOf)), rules: Arr.length(chosen) };
  });

/** @internal */
export const commitsCheck = (
  context: ToolContext<H56mSettings>,
): Effect.Effect<Outcome, ToolError, ToolServices> =>
  Effect.gen(function* check() {
    const range = pipe(
      Arr.head(context.arguments),
      Option.getOrElse(() => DEFAULT_RANGE),
    );
    const partial = yield* lacksHistory(context.root).pipe(Effect.mapError(toolFailed("h56m")));
    const source = sourceOf(partial, range);
    const outcome = yield* scanned(context, source);
    const counted = yield* countOf(context.root, source, range);
    return { ...outcome, commits: Option.getOrUndefined(counted) };
  });

/** @internal */
export const stagedCheck = (
  context: ToolContext<H56mSettings>,
): Effect.Effect<Outcome, ToolError, ToolServices> => scanned(context, { type: "staged" });
