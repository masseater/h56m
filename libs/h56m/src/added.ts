import { toolFailed } from "@r_masseater/vpa";
import type { mergeOutcomes, installAll } from "@r_masseater/vpa";
import { checkNative } from "@r_masseater/vpa-lintframe/addon";
import { Array as Arr, Effect, Number as Num, Option, Record as Rec, Struct, pipe } from "effect";

import { textsOf } from "#/changes.ts";
import type { ChangedText } from "#/changes.ts";
import { inCommit } from "#/lint.ts";
import type { NativeChecks, Place } from "#/lint.ts";
import type { NativeChanges } from "#/native.ts";

type Finding = ReturnType<typeof mergeOutcomes>["findings"][number];

type ToolError = Effect.Error<typeof installAll>;

/** @hime5 h56m.added.commit */
type Commit = Arr.NonEmptyReadonlyArray<ChangedText>;

/** @hime5 h56m.added.added */
interface Added {
  readonly finding: Finding;
  readonly commit: string | undefined;
}

const addsTo =
  (texts: Commit) =>
  ({ file, line }: Finding): boolean =>
    pipe(
      texts,
      Arr.filter(({ path }) => path === file),
      Arr.flatMap(({ added }) => added),
      Arr.some(([minimum, maximum]) =>
        Option.match(Option.fromUndefinedOr(line), {
          onNone: () => true,
          onSome: Num.between({ minimum, maximum }),
        }),
      ),
    );

const checkCommit =
  (root: string, rules: NativeChecks) =>
  (texts: Commit): Effect.Effect<readonly Added[], ToolError> => {
    const { commit } = Arr.headNonEmpty(texts);
    const files = pipe(texts, Arr.map(Struct.pick(["path", "text"])));
    const isAdded = addsTo(texts);
    return checkNative({ root, files, read: {} })(rules).pipe(
      Effect.map(Arr.filter(isAdded)),
      Effect.map(Arr.map((finding) => ({ finding, commit }))),
    );
  };

const commitsOf = (texts: readonly ChangedText[]): readonly Commit[] =>
  pipe(
    texts,
    Arr.groupBy(({ commit }) => commit ?? ""),
    Rec.values,
  );

const keyOf = ({ finding: { rule, file, line, message } }: Added): string =>
  Arr.join([rule, file, String(line), message], "\n");

const reported = ([{ finding, commit }]: Arr.NonEmptyReadonlyArray<Added>): Finding => ({
  ...Struct.omit(finding, ["fix"]),
  message: inCommit(finding.message, commit),
});

const oncePerPlace = (found: readonly (readonly Added[])[]): readonly Finding[] =>
  pipe(found, Arr.flatten, Arr.groupBy(keyOf), Rec.values, Arr.map(reported));

/** @internal */
export const addedIn = (root: string, changes: NativeChanges): Place => ({
  secrets: (detector, paths) => detector.scanChanges({ changes, paths }),
  native: (rules, paths): ReturnType<Place["native"]> => {
    const check = checkCommit(root, rules);
    return textsOf(changes, paths).pipe(
      Effect.mapBoth({ onFailure: toolFailed("h56m"), onSuccess: commitsOf }),
      Effect.flatMap((commits) => Effect.forEach(commits, check, { concurrency: 1 })),
      Effect.map(oncePerPlace),
    );
  },
});
