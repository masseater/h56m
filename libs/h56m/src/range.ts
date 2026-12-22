import { Array as Arr, Effect, Option, String as Str, pipe } from "effect";
import type { PlatformError } from "effect";
import { ChildProcess, ChildProcessSpawner } from "effect/process";

import type { GitSource } from "#/finding.ts";

/** @hime5 h56m.range.success-exit */
const SUCCESS = 0;

/** @hime5 h56m.range.range-separator */
const RANGE = "..";

/** @hime5 h56m.range.head */
const HEAD = "HEAD";

/** @internal */
export const lacksHistory = (
  root: string,
): Effect.Effect<boolean, PlatformError.PlatformError, ChildProcessSpawner.ChildProcessSpawner> =>
  Effect.gen(function* history() {
    const spawner = yield* ChildProcessSpawner.ChildProcessSpawner;
    const shallow = yield* spawner.string(
      ChildProcess.make("git", ["rev-parse", "--is-shallow-repository"], { cwd: root }),
    );
    const promisor = yield* spawner.exitCode(
      ChildProcess.make("git", ["config", "--get", "remote.origin.promisor"], { cwd: root }),
    );
    return Str.trim(shallow) === "true" || promisor === SUCCESS;
  });

const historyOf = (range: string): GitSource =>
  pipe(
    Str.split(range, RANGE),
    Arr.match({
      onEmpty: (): GitSource => ({ type: "history", head: HEAD }),
      onNonEmpty: ([base, ...rest]): GitSource =>
        Arr.match(rest, {
          onEmpty: (): GitSource => ({ type: "history", head: range }),
          onNonEmpty: ([head]): GitSource => ({ type: "history", bases: [base], head }),
        }),
    }),
  );

/** @internal */
export const sourceOf = (partial: boolean, range: string): GitSource => {
  if (partial) {
    return { type: "snapshot", revision: HEAD };
  }
  return historyOf(range);
};

/** @internal */
export const countCommits = (
  root: string,
  range: string,
): Effect.Effect<
  Option.Option<number>,
  PlatformError.PlatformError,
  ChildProcessSpawner.ChildProcessSpawner
> =>
  Effect.gen(function* count() {
    const spawner = yield* ChildProcessSpawner.ChildProcessSpawner;
    const output = yield* spawner.string(
      ChildProcess.make("git", ["rev-list", "--count", range], { cwd: root }),
    );
    return pipe(Str.trim(output), Option.liftPredicate(Str.isNonEmpty), Option.map(Number));
  });

/**
 * @internal
 * @hime5 h56m.range.default-range
 */
export const DEFAULT_RANGE = HEAD;
