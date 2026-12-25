import { toolFailed } from "@r_masseater/vpa";
import type { mergeOutcomes, installAll, defineTool } from "@r_masseater/vpa";
import type { defineLinter } from "@r_masseater/vpa-lintframe";
import { checkNative, encodeInput, isNativeRule } from "@r_masseater/vpa-lintframe/addon";
import { Array as Arr, Effect, FileSystem, Option, Path, pipe } from "effect";

import { detectorOf } from "#/detector.ts";
import type { FilesScan } from "#/detector.ts";
import { engineRulesOf } from "#/engine.ts";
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

type NativeRule = Parameters<ReturnType<typeof checkNative>>[0]["rule"];

/** @hime5 h56m.lint.read-file */
interface ReadFile {
  readonly path: string;
  readonly text: string;
}

/** @hime5 h56m.lint.data-rule */
type DataRule = ActiveRule<H56mRule>;

const isDataRule = (active: Active): active is DataRule => !isNativeRule(active.rule);

const isNativeActive = (active: Active): active is ActiveRule<NativeRule> =>
  isNativeRule(active.rule);

const findingOf = (secret: Secret): Finding => ({
  rule: secret.rule,
  file: secret.path,
  line: secret.line,
  column: secret.column,
  message: `${secret.description} sha256:${secret.digest}`,
});

const isRegularFile = (file: string): Effect.Effect<boolean, never, FileSystem.FileSystem> =>
  Effect.gen(function* regular() {
    const fs = yield* FileSystem.FileSystem;
    const linked = yield* fs.readLink(file).pipe(Effect.option);
    const info = yield* fs.stat(file).pipe(Effect.option);
    return Option.isNone(linked) && Option.exists(info, ({ type }) => type === "File");
  });

const readIn =
  (root: string) =>
  (
    path: string,
  ): Effect.Effect<readonly ReadFile[], ToolError, FileSystem.FileSystem | Path.Path> =>
    Effect.gen(function* read() {
      const fs = yield* FileSystem.FileSystem;
      const join = yield* Path.Path;
      const file = join.join(root, path);
      const regular = yield* isRegularFile(file);
      if (!regular) {
        return [];
      }
      const bytes = yield* fs.readFile(file);
      return [{ path, text: new TextDecoder().decode(bytes) }];
    });

const scanData = (
  files: FilesScan,
  rules: readonly DataRule[],
  settings: Own,
): Effect.Effect<readonly Finding[], ToolError> =>
  Arr.match(rules, {
    onEmpty: () => Effect.succeed<readonly Finding[]>([]),
    onNonEmpty: () => {
      const engine = engineRulesOf(
        pipe(
          rules,
          Arr.map(({ id, rule }) => ({ id, rule })),
        ),
      );
      return detectorOf({
        rules: engine.rules,
        prefilter: engine.prefilter,
        filter: settings.filter ?? "",
        ignoredSecrets: settings.ignoredSecrets ?? [],
      }).pipe(
        Effect.flatMap((detector) => detector.scanFiles(files)),
        Effect.mapBoth({ onFailure: toolFailed("h56m"), onSuccess: Arr.map(findingOf) }),
      );
    },
  });

const scanNative = (
  root: string,
  paths: readonly string[],
  rules: readonly ActiveRule<NativeRule>[],
): Effect.Effect<readonly Finding[], ToolError, ToolServices> =>
  Arr.match(rules, {
    onEmpty: () => Effect.succeed<readonly Finding[]>([]),
    onNonEmpty: () =>
      Effect.forEach(paths, readIn(root), { concurrency: 1 }).pipe(
        Effect.map(Arr.flatten),
        Effect.flatMap((files) => encodeInput({ root, files, read: {} })),
        Effect.flatMap((input) => Effect.forEach(rules, checkNative(input), { concurrency: 1 })),
        Effect.map(Arr.flatten),
      ),
  });

const lintGroup =
  (root: string, settings: Own) =>
  ({ files, rules }: LintGroup): Effect.Effect<readonly Finding[], ToolError, ToolServices> => {
    const data = pipe(rules, Arr.filter(isDataRule));
    const native = pipe(rules, Arr.filter(isNativeActive));
    return Effect.all(
      [scanData({ root, paths: files }, data, settings), scanNative(root, files, native)],
      {
        concurrency: 1,
      },
    ).pipe(Effect.map(Arr.flatten));
  };

/** @internal */
export const lint = ({
  root,
  groups,
  settings,
}: LintCall): Effect.Effect<readonly Finding[], ToolError, ToolServices> =>
  Effect.forEach(groups, lintGroup(root, settings), { concurrency: 1 }).pipe(
    Effect.map(Arr.flatten),
  );
