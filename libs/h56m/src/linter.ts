import { defineLinter } from "@r_masseater/vpa-lintframe";

import { filesIn } from "#/files.ts";
import { lintAt } from "#/lint.ts";
import type { H56mRule } from "#/rule.ts";
import { OwnSchema } from "#/settings.ts";

/**
 * @hime5 h56m.linter.linter
 * @stability experimental
 */
export const linter: ReturnType<typeof defineLinter<H56mRule, typeof OwnSchema.fields>> =
  defineLinter({
    files: ["**"],
    scope: "file",
    settings: OwnSchema,
    lint: (call) => lintAt(filesIn(call.root))(call),
  });
