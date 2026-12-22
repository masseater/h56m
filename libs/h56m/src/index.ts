import { defineTool } from "@r_masseater/vpa";

import { commitsCheck, stagedCheck } from "#/commits.ts";
import { linter } from "#/linter.ts";
import manifest from "#package.json" with { type: "json" };

type Frame = typeof linter;

/** @hime5 h56m.index.h56m */
const H56M: ReturnType<typeof defineTool<"h56m", Frame["settings"]["Type"], unknown>> = defineTool({
  key: "h56m",
  manifest,
  module: import.meta.url,
  settings: linter.settings,
  check: linter.check,
  commands: {
    commits: {
      description:
        "Scans the lines that the commits of a range add; the argument is a range such as origin/main..HEAD",
      run: commitsCheck,
    },
    staged: {
      description: "Scans the lines that the staged changes add, for a pre-commit hook",
      run: stagedCheck,
    },
  },
});

/** @stability experimental */
export const h56m = (): typeof H56M => H56M;

export const defineRule: Frame["defineRule"] = linter.defineRule;

export const definePlugin: Frame["definePlugin"] = linter.definePlugin;

export const nativePlugin: Frame["nativePlugin"] = linter.nativePlugin;

/** @stability experimental */
export const resolve: Frame["resolve"] = linter.resolve;

export { chosenIn, makeDetector } from "#/detector.ts";
