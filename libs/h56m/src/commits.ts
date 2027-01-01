import { checksFailed, toolFailed } from "@r_masseater/vpa";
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

import { changesOf, sourceOf } from "#/changes/index.ts";
import type { GitSource, Message } from "#/changes/index.ts";
import { lintAdded, lintMessages } from "#/lint/index.ts";
import { linter } from "#/linter.ts";
import type { H56mSettings } from "#/settings.ts";
import type { Finding, Outcome, ToolContext, ToolError, ToolServices } from "#/tool.ts";

/** @hime5 h56m.commits.no-position */
const NO_POSITION = 0;

/** @hime5 h56m.commits.by-place */
const byPlace: Order.Order<Finding> = Order.combineAll([
  Order.mapInput(Str.Order, ({ file }: Finding) => file),
  Order.mapInput(Num.Order, ({ line }: Finding) => line ?? NO_POSITION),
  Order.mapInput(Num.Order, ({ column }: Finding) => column ?? NO_POSITION),
  Order.mapInput(Str.Order, ({ rule }: Finding) => rule),
]);

type Plan = Effect.Success<ReturnType<typeof linter.plan>>;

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
            lintMessages(root, messages)({ ...plan, groups: [{ files: [], rules }] }),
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
    const plan = yield* linter.plan({ key, root, settings, files: changes.paths });
    const added = yield* lintAdded(root, changes)(plan);
    const messages = yield* changes.messages.pipe(Effect.mapError(toolFailed("h56m")));
    const said = yield* inMessages(context, plan)(messages);
    return {
      findings: Arr.sort([...added, ...said], byPlace),
      rules: plan.rules,
      commits: Option.getOrUndefined(changes.commits),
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
