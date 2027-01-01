import { GIT_HEAD } from "@r_masseater/glossary";
import { checksFailed } from "@r_masseater/vpa";
import { Array as Arr, Effect, Option, String as Str } from "effect";

import type { ToolError } from "#/tool.ts";

import type { GitSource } from "./changes.ts";

/** @hime5 h56m.range.between */
const BETWEEN = "..";

/** @hime5 h56m.range.either-side */
const EITHER_SIDE = "...";

/** @hime5 h56m.range.most-ends */
const MOST_ENDS = 2;

const refuse = (reason: string): Effect.Effect<never, ToolError> =>
  Effect.fail(checksFailed(`h56m commits ${reason}`));

const historyOf = (range: string): GitSource => {
  const [base, head] = Str.split(range, BETWEEN);
  return Option.match(Option.fromUndefinedOr(head), {
    onNone: () => ({ type: "history", head: range }),
    onSome: (last) => ({
      type: "history",
      ...Option.match(Option.liftPredicate(base, Str.isNonEmpty), {
        onNone: () => ({}),
        onSome: (first) => ({ base: first }),
      }),
      head: Option.getOrElse(Option.liftPredicate(last, Str.isNonEmpty), () => GIT_HEAD),
    }),
  });
};

/** @internal */
export const sourceOf = (range: string): Effect.Effect<GitSource, ToolError> => {
  if (Str.isEmpty(range) || Arr.length(Str.split(range, BETWEEN)) > MOST_ENDS) {
    return refuse(`takes one range such as origin/main..HEAD, not "${range}"`);
  }
  if (Str.includes(EITHER_SIDE)(range)) {
    const written = Str.replace(EITHER_SIDE, BETWEEN)(range);
    return refuse(`reads the commits that one side adds, write ${written} instead of ${range}`);
  }
  return Effect.succeed(historyOf(range));
};
