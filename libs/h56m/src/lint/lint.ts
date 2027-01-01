import { toolFailed } from "@r_masseater/vpa";
import type { defineLinter } from "@r_masseater/vpa-lintframe";
import { isNativeRule } from "@r_masseater/vpa-lintframe/addon";
import { Array as Arr, Boolean as Bool, Effect, Record as Rec, pipe } from "effect";

import { detectorFor } from "#/detector/index.ts";
import type { Chosen, Finding as Secret } from "#/detector/index.ts";
import type { H56mRule } from "#/rule.ts";
import type { Own, OwnSchema } from "#/settings.ts";
import type { Finding, ToolError, ToolServices } from "#/tool.ts";

import { inCommit } from "./commit.ts";
import type { NativeChecks, Place } from "./place.ts";

type FrameLint = Parameters<typeof defineLinter<H56mRule, typeof OwnSchema.fields>>[0]["lint"];

type LintCall = Parameters<FrameLint>[0];

type LintGroup = LintCall["groups"][number];

type Active = LintGroup["rules"][number];

/** @hime5 h56m.lint.linted */
type Linted = Effect.Success<ReturnType<FrameLint>>;

const dataRuleOf = ({ id, rule }: Active): readonly Chosen[] => {
  if (isNativeRule(rule)) {
    return [];
  }
  return [{ id, rule }];
};

const nativeRuleOf = ({ id, rule, options }: Active): NativeChecks => {
  if (isNativeRule(rule)) {
    return [{ id, rule, options }];
  }
  return [];
};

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

const secretsIn =
  (place: Place, { filter = "", ignoredSecrets = [] }: Own, files: readonly string[]) =>
  (rules: readonly Chosen[]): Effect.Effect<readonly Finding[], ToolError, ToolServices> =>
    detectorFor({ rules, filter, ignoredSecrets }).pipe(
      Effect.flatMap((detector) => place.secrets(detector, files)),
      Effect.mapBoth({ onFailure: toolFailed("h56m"), onSuccess: Arr.map(findingOf) }),
    );

const lintGroup =
  (place: Place, settings: Own) =>
  ({ files, rules }: LintGroup): Effect.Effect<Linted, ToolError, ToolServices> => {
    const secrets = Arr.match(pipe(rules, Arr.flatMap(dataRuleOf)), {
      onEmpty: () => Effect.succeed<readonly Finding[]>([]),
      onNonEmpty: secretsIn(place, settings, files),
    });
    const native = Arr.match(pipe(rules, Arr.flatMap(nativeRuleOf)), {
      onEmpty: () => Effect.succeed<Linted>({ findings: [] }),
      onNonEmpty: (chosen) => place.native(chosen, files),
    });
    return Effect.all([secrets, native], { concurrency: 1 }).pipe(
      Effect.map(([found, { findings, reads = {} }]) => ({
        findings: [...found, ...findings],
        reads,
      })),
    );
  };

const joined = (lints: readonly Linted[]): Linted => ({
  findings: pipe(
    lints,
    Arr.flatMap(({ findings }) => findings),
  ),
  reads: pipe(
    lints,
    Arr.flatMap(({ reads = {} }) => Rec.toEntries(reads)),
    Rec.fromEntries,
  ),
});

/**
 * @hime5 h56m.lint.lint
 * @internal
 */
export type Lint = (call: LintCall) => Effect.Effect<Linted, ToolError, ToolServices>;

/** @internal */
export const lintAt =
  (place: Place): Lint =>
  ({ groups, settings }) =>
    Effect.forEach(groups, lintGroup(place, settings), { concurrency: 1 }).pipe(Effect.map(joined));
