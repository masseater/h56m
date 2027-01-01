import { toolFailed } from "@r_masseater/vpa";
import type { defineLinter } from "@r_masseater/vpa-lintframe";
import { isNativeRule } from "@r_masseater/vpa-lintframe/addon";
import { Array as Arr, Boolean as Bool, Effect, pipe } from "effect";

import { detectorFor } from "#/detector/index.ts";
import type { Finding as Secret } from "#/detector/index.ts";
import type { H56mRule } from "#/rule.ts";
import type { Own, OwnSchema } from "#/settings.ts";
import type { Finding, ToolError, ToolServices } from "#/tool.ts";

import { inCommit } from "./commit.ts";
import type { NativeChecks, Place } from "./place.ts";

type LintCall = Parameters<
  Parameters<typeof defineLinter<H56mRule, typeof OwnSchema.fields>>[0]["lint"]
>[0];

type LintGroup = LintCall["groups"][number];

type Active = LintGroup["rules"][number];

type ActiveRule<Given> = Omit<Active, "rule"> & Readonly<{ rule: Given }>;

const isDataRule = (active: Active): active is ActiveRule<H56mRule> => !isNativeRule(active.rule);

const isNativeActive = (active: Active): active is NativeChecks[number] =>
  isNativeRule(active.rule);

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
        detectorFor({
          rules: chosen,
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

/**
 * @hime5 h56m.lint.lint
 * @internal
 */
export type Lint = (call: LintCall) => Effect.Effect<readonly Finding[], ToolError, ToolServices>;

/** @internal */
export const lintAt =
  (place: Place): Lint =>
  ({ groups, settings }) =>
    Effect.forEach(groups, lintGroup(place, settings), { concurrency: 1 }).pipe(
      Effect.map(Arr.flatten),
    );
