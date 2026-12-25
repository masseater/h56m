import { checksFailed, toolFailed } from "@r_masseater/vpa";
import type { mergeOutcomes, defineTool, installAll } from "@r_masseater/vpa";
import {
  Array as Arr,
  Effect,
  Number as Num,
  Option,
  Order,
  String as Str,
  Struct,
  pipe,
} from "effect";

import { addedIn } from "#/added.ts";
import { changesOf, messagesOf } from "#/changes.ts";
import type { Message } from "#/changes.ts";
import type { GitSource } from "#/finding.ts";
import { lintAt } from "#/lint.ts";
import { linter } from "#/linter.ts";
import { messagesIn } from "#/messages.ts";
import { sourceOf } from "#/range.ts";
import type { H56mSettings } from "#/settings.ts";

type Outcome = ReturnType<typeof mergeOutcomes>;

type Finding = Outcome["findings"][number];

type ToolContext<Given> = Parameters<
  NonNullable<Parameters<typeof defineTool<string, Given, unknown>>[0]["check"]>
>[0];

type ToolError = Effect.Error<typeof installAll>;

type ToolServices = Effect.Services<
  ReturnType<NonNullable<Parameters<typeof defineTool>[0]["check"]>>
>;

/** @hime5 h56m.commits.no-position */
const NO_POSITION = 0;

/** @hime5 h56m.commits.by-place */
const byPlace: Order.Order<Finding> = Order.combineAll([
  Order.mapInput(Str.Order, ({ file }: Finding) => file),
  Order.mapInput(Num.Order, ({ line }: Finding) => line ?? NO_POSITION),
  Order.mapInput(Num.Order, ({ column }: Finding) => column ?? NO_POSITION),
  Order.mapInput(Str.Order, ({ rule }: Finding) => rule),
]);

type Plan = Parameters<ReturnType<typeof lintAt>>[0];

const withoutOverrides = (settings: H56mSettings): H56mSettings => ({
  ...Struct.omit(settings, ["overrides"]),
  extends: pipe(settings.extends ?? [], Arr.map(withoutOverrides)),
});

const inMessages = (
  { root, settings }: ToolContext<H56mSettings>,
  plan: Plan,
): ((messages: readonly Message[]) => Effect.Effect<readonly Finding[], ToolError, ToolServices>) =>
  Arr.match({
    onEmpty: () => Effect.succeed([]),
    onNonEmpty: (messages) =>
      linter
        .resolve({ root, settings: withoutOverrides(settings), file: "" })
        .pipe(
          Effect.flatMap((rules) =>
            lintAt(messagesIn(root, messages))({ ...plan, groups: [{ files: [], rules }] }),
          ),
        ),
  });

const scanned = (
  context: ToolContext<H56mSettings>,
  source: GitSource,
): Effect.Effect<Outcome, ToolError, ToolServices> =>
  Effect.gen(function* scan() {
    const { key, root, settings } = context;
    const changes = yield* changesOf({ root, source }).pipe(Effect.mapError(toolFailed("h56m")));
    const plan = yield* linter.plan({ key, root, settings, files: changes.paths() });
    const added = yield* lintAt(addedIn(root, changes))(plan);
    const messages = yield* messagesOf(changes).pipe(Effect.mapError(toolFailed("h56m")));
    const said = yield* inMessages(context, plan)(messages);
    return {
      findings: Arr.sort([...added, ...said], byPlace),
      rules: plan.rules,
      commits: Option.getOrUndefined(Option.fromNullOr(changes.commits())),
    };
  });

/** @internal */
export const commitsCheck = (
  context: ToolContext<H56mSettings>,
): Effect.Effect<Outcome, ToolError, ToolServices> =>
  sourceOf(context.arguments).pipe(Effect.flatMap((source) => scanned(context, source)));

/** @internal */
export const stagedCheck = (
  context: ToolContext<H56mSettings>,
): Effect.Effect<Outcome, ToolError, ToolServices> =>
  Arr.match(context.arguments, {
    onEmpty: () => scanned(context, { type: "staged" }),
    onNonEmpty: (given) =>
      Effect.fail(checksFailed(`h56m staged takes no argument, not ${Arr.join(given, " ")}`)),
  });
