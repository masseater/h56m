import { toolFailed } from "@r_masseater/vpa";
import type { Outcome, ToolContext, ToolError, ToolServices } from "@r_masseater/vpa";
import { Array as Arr, Effect, Option, pipe } from "effect";

import { chosenOf } from "#/chosen.ts";
import { findingOf, restrictedTo } from "#/kept.ts";
import { linter } from "#/linter.ts";
import { DEFAULT_RANGE, lacksHistory, sourceOf } from "#/range.ts";
import { countOf, detectorOver } from "#/scan.ts";
import type { H56mSettings } from "#/settings.ts";

/** @internal */
export const commitsCheck = (
  context: ToolContext<H56mSettings>,
): Effect.Effect<Outcome, ToolError, ToolServices> =>
  Effect.gen(function* check() {
    const range = pipe(
      Arr.head(context.arguments),
      Option.getOrElse(() => DEFAULT_RANGE),
    );
    yield* linter.resolve({ root: context.root, settings: context.settings, file: "" });
    const chosen = chosenOf(context.settings);
    const partial = yield* lacksHistory(context.root).pipe(Effect.mapError(toolFailed("h56m")));
    const source = sourceOf(partial, range);
    const detector = yield* detectorOver(chosen, context.settings);
    const found = yield* detector
      .scanGit({ root: context.root, source })
      .pipe(Effect.mapError(toolFailed("h56m")));
    const kept = yield* restrictedTo(context, found);
    const counted = yield* countOf(context.root, source, range);
    return {
      findings: pipe(kept, Arr.map(findingOf)),
      rules: Arr.length(chosen),
      commits: Option.getOrUndefined(counted),
    };
  });
