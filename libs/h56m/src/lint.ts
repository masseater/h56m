import { toolFailed } from "@r_masseater/vpa";
import type { mergeOutcomes, installAll, defineTool } from "@r_masseater/vpa";
import type { defineLinter } from "@r_masseater/vpa-lintframe";
import { isNativeRule } from "@r_masseater/vpa-lintframe/addon";
import type { checkNative } from "@r_masseater/vpa-lintframe/addon";
import { Array as Arr, Boolean as Bool, Effect, Option, String as Str, pipe } from "effect";

import { detectorOf } from "#/detector.ts";
import type { Detector } from "#/detector.ts";
import { engineRulesOf } from "#/engine.ts";
import type { H56mError } from "#/errors.ts";
import type { Finding as Secret } from "#/finding.ts";
import type { H56mRule } from "#/rule.ts";
import type { Own, OwnSchema } from "#/settings.ts";

type Finding = ReturnType<typeof mergeOutcomes>["findings"][number];

type ToolError = Effect.Error<typeof installAll>;

type ToolServices = Effect.Services<
  ReturnType<NonNullable<Parameters<typeof defineTool>[0]["check"]>>
>;

type LintCall = Parameters<
  Parameters<typeof defineLinter<H56mRule, typeof OwnSchema.fields>>[0]["lint"]
>[0];

type LintGroup = LintCall["groups"][number];

type Active = LintGroup["rules"][number];

type ActiveRule<Given> = Omit<Active, "rule"> & Readonly<{ rule: Given }>;

/** @internal */
export type NativeChecks = Parameters<ReturnType<typeof checkNative>>[0];

/**
 * @hime5 h56m.lint.place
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
  ) => Effect.Effect<readonly Finding[], ToolError, ToolServices>;
}

/** @hime5 h56m.lint.short-commit */
const SHORT_COMMIT = 12;

const isDataRule = (active: Active): active is ActiveRule<H56mRule> => !isNativeRule(active.rule);

const isNativeActive = (active: Active): active is NativeChecks[number] =>
  isNativeRule(active.rule);

/** @internal */
export const shortCommit: (commit: string) => string = Str.takeLeft(SHORT_COMMIT);

/** @internal */
export const inCommit = (message: string, commit: string | undefined): string =>
  pipe(
    Option.fromNullishOr(commit),
    Option.map((id) => `${message} (commit ${shortCommit(id)})`),
    Option.getOrElse(() => message),
  );

/** @hime5 h56m.lint.end-column */
const END_COLUMN = 1;

const lengthOf = ({ line, column, endLine, endColumn }: Secret): Pick<Finding, "length"> =>
  Bool.match(line === endLine, {
    onFalse: () => ({}),
    onTrue: () => ({ length: endColumn - column + END_COLUMN }),
  });

const findingOf = (secret: Secret): Finding => ({
  rule: secret.rule,
  file: secret.path,
  line: secret.line,
  column: secret.column,
  ...lengthOf(secret),
  excerpt: secret.excerpt,
  message: inCommit(`${secret.description} sha256:${secret.digest}`, secret.commit),
});

const lintGroup =
  (place: Place, settings: Own) =>
  ({ files, rules }: LintGroup): Effect.Effect<readonly Finding[], ToolError, ToolServices> => {
    const secrets = Arr.match(pipe(rules, Arr.filter(isDataRule)), {
      onEmpty: () => Effect.succeed<readonly Finding[]>([]),
      onNonEmpty: (chosen) =>
        detectorOf({
          rules: engineRulesOf(chosen),
          filter: settings.filter ?? "",
          ignoredSecrets: settings.ignoredSecrets ?? [],
        }).pipe(
          Effect.flatMap((detector) => place.secrets(detector, files)),
          Effect.mapBoth({ onFailure: toolFailed("h56m"), onSuccess: Arr.map(findingOf) }),
        ),
    });
    const native = Arr.match(pipe(rules, Arr.filter(isNativeActive)), {
      onEmpty: () => Effect.succeed<readonly Finding[]>([]),
      onNonEmpty: (chosen) => place.native(chosen, files),
    });
    return Effect.all([secrets, native], { concurrency: 1 }).pipe(Effect.map(Arr.flatten));
  };

/** @internal */
export const lintAt =
  (place: Place) =>
  ({ groups, settings }: LintCall): Effect.Effect<readonly Finding[], ToolError, ToolServices> =>
    Effect.forEach(groups, lintGroup(place, settings), { concurrency: 1 }).pipe(
      Effect.map(Arr.flatten),
    );
