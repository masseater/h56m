import { selects } from "@r_masseater/quinvaro/glob";
import type { Finding, ToolContext, ToolError, ToolServices } from "@r_masseater/vpa";
import { Array as Arr, Effect, Option, String as Str, pipe } from "effect";

import { ignoresOf } from "#/chosen.ts";
import type { Finding as Secret } from "#/finding.ts";
import { linter } from "#/linter.ts";
import type { H56mSettings } from "#/settings.ts";

/** @hime5 h56m.kept.short-commit */
const SHORT_COMMIT = 12;

/** @hime5 h56m.kept.start */
const START = 0;

const commitOf = (secret: Secret): string =>
  pipe(
    Option.fromNullishOr(secret.commit),
    Option.map((commit) => ` (commit ${Str.slice(START, SHORT_COMMIT)(commit)})`),
    Option.getOrElse(() => ""),
  );

/** @internal */
export const findingOf = (secret: Secret): Finding => ({
  rule: secret.rule,
  file: secret.path,
  line: secret.line,
  column: secret.column,
  message: `${secret.description} sha256:${secret.digest}${commitOf(secret)}`,
});

const appliesTo =
  (context: ToolContext<H56mSettings>) =>
  (secret: Secret): Effect.Effect<boolean, ToolError, ToolServices> =>
    linter
      .resolve({ root: context.root, settings: context.settings, file: secret.path })
      .pipe(Effect.map(Arr.some(({ id }) => id === secret.rule)));

/** @internal */
export const restrictedTo = (
  context: ToolContext<H56mSettings>,
  found: readonly Secret[],
): Effect.Effect<readonly Secret[], ToolError, ToolServices> =>
  pipe(
    found,
    Arr.filter(({ path }) => !selects(ignoresOf(context.settings))(path)),
    (kept) => Effect.filter(kept, appliesTo(context), { concurrency: 1 }),
  );
