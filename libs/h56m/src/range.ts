import { checksFailed } from "@r_masseater/vpa";
import type { installAll } from "@r_masseater/vpa";
import { Array as Arr, Effect, Option, String as Str } from "effect";

import type { GitSource } from "#/finding.ts";

type ToolError = Effect.Error<typeof installAll>;

/** @hime5 h56m.range.head */
const HEAD = "HEAD";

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
      head: Option.getOrElse(Option.liftPredicate(last, Str.isNonEmpty), () => HEAD),
    }),
  });
};

const sourceIn = (
  given: Arr.NonEmptyReadonlyArray<string>,
): Effect.Effect<GitSource, ToolError> => {
  const [range, ...rest] = given;
  const isOne = Arr.isReadonlyArrayEmpty(rest) && Str.isNonEmpty(range);
  if (!isOne || Arr.length(Str.split(range, BETWEEN)) > MOST_ENDS) {
    return refuse(`takes one range such as origin/main..HEAD, not "${Arr.join(given, " ")}"`);
  }
  if (Str.includes(EITHER_SIDE)(range)) {
    const written = Str.replace(EITHER_SIDE, BETWEEN)(range);
    return refuse(`reads the commits that one side adds, write ${written} instead of ${range}`);
  }
  return Effect.succeed(historyOf(range));
};

/** @internal */
export const sourceOf = (given: readonly string[]): Effect.Effect<GitSource, ToolError> =>
  Arr.match(given, {
    onEmpty: () => refuse("reads a range of commits, write h56m commits origin/main..HEAD"),
    onNonEmpty: sourceIn,
  });
