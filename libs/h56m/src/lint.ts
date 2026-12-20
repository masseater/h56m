import { toolFailed } from "@r_masseater/vpa";
import type { Finding, ToolError, ToolServices } from "@r_masseater/vpa";
import type { ActiveRule, Lint, LintGroup } from "@r_masseater/vpa-lintframe";
import { checkNative, encodeInput, isNativeRule } from "@r_masseater/vpa-lintframe/addon";
import type { NativeRule } from "@r_masseater/vpa-lintframe/addon";
import { Array as Arr, Effect, FileSystem, Path, pipe } from "effect";

import { detectorOf } from "#/detector.ts";
import { engineRulesOf } from "#/engine.ts";
import type { Finding as Secret } from "#/finding.ts";
import type { H56mRule } from "#/rule.ts";
import type { Own } from "#/settings.ts";

/** @hime5 h56m.lint.read-file */
interface ReadFile {
  readonly path: string;
  readonly text: string;
}

/** @hime5 h56m.lint.active */
type Active = ActiveRule<H56mRule | NativeRule>;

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

const readIn =
  (root: string) =>
  (path: string): Effect.Effect<ReadFile, ToolError, FileSystem.FileSystem | Path.Path> =>
    Effect.gen(function* read() {
      const fs = yield* FileSystem.FileSystem;
      const join = yield* Path.Path;
      const bytes = yield* fs.readFile(join.join(root, path));
      return { path, text: new TextDecoder().decode(bytes) };
    });

const scanData = (
  files: readonly ReadFile[],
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
        Effect.flatMap((detector) =>
          Effect.forEach(files, (file) => detector.scanText(file), { concurrency: 1 }),
        ),
        Effect.map(Arr.flatten),
        Effect.mapBoth({ onFailure: toolFailed("h56m"), onSuccess: Arr.map(findingOf) }),
      );
    },
  });

const scanNative = (
  root: string,
  files: readonly ReadFile[],
  rules: readonly ActiveRule<NativeRule>[],
): Effect.Effect<readonly Finding[], ToolError> =>
  Arr.match(rules, {
    onEmpty: () => Effect.succeed<readonly Finding[]>([]),
    onNonEmpty: () =>
      encodeInput({ root, files, read: {} }).pipe(
        Effect.flatMap((input) => Effect.forEach(rules, checkNative(input), { concurrency: 1 })),
        Effect.map(Arr.flatten),
      ),
  });

const scanGroup =
  (root: string, settings: Own, group: LintGroup<H56mRule | NativeRule>) =>
  (files: readonly ReadFile[]): Effect.Effect<readonly Finding[], ToolError> => {
    const data = pipe(group.rules, Arr.filter(isDataRule));
    const native = pipe(group.rules, Arr.filter(isNativeActive));
    return Effect.all([scanData(files, data, settings), scanNative(root, files, native)], {
      concurrency: 1,
    }).pipe(Effect.map(Arr.flatten));
  };

const lintGroup =
  (root: string, settings: Own) =>
  (
    group: LintGroup<H56mRule | NativeRule>,
  ): Effect.Effect<readonly Finding[], ToolError, ToolServices> =>
    Effect.forEach(group.files, readIn(root), { concurrency: 1 }).pipe(
      Effect.flatMap(scanGroup(root, settings, group)),
    );

/** @internal */
export const lint: Lint<H56mRule, Own> = ({ root, groups, settings }) =>
  Effect.forEach(groups, lintGroup(root, settings), { concurrency: 1 }).pipe(
    Effect.map(Arr.flatten),
  );
