import { defineTool } from "@r_masseater/vpa";

import { commitsCheck } from "#/commits.ts";
import { linter } from "#/linter.ts";
import manifest from "#package.json" with { type: "json" };

/** @hime5 h56m.index.h56m */
export const h56m = defineTool({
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
  },
});

export const { defineRule, definePlugin, nativePlugin } = linter;

/** @stability experimental */
export const resolve: typeof linter.resolve = linter.resolve;

export { chosenIn, makeDetector } from "#/detector.ts";
export type { Detector, DetectorConfig, GitScan, TextScan } from "#/detector.ts";
export type { Chosen } from "#/engine.ts";
export { H56mError } from "#/errors.ts";
export type { Confidence, Component, H56mRule } from "#/rule.ts";
export type { Finding, GitSource } from "#/finding.ts";
export type { H56mSettings, Own } from "#/settings.ts";
