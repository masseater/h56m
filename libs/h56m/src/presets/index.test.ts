import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import { Array as Arr, Effect, FileSystem } from "effect";
import { expect } from "vite-plus/test";

import type { Finding } from "#/config/index.ts";
import { makeDetector } from "#/detector.ts";
import type { H56mError } from "#/errors.ts";

import { betterleaks } from "./index.ts";

/**
 * Fake GitHub personal access token, joined at run time so the source does not itself hold a
 * secret.
 * @hime5 h56m.test.presets-index.github-token
 */
const GITHUB = Arr.join(["ghp", "4Fq8sLm2Zt9Wn6Rb1Yc3Xv7Hk5Pd0Ja8Qe2T"], "_");

/**
 * Fake AWS access key id, joined at run time so the source does not itself hold a secret.
 * @hime5 h56m.test.presets-index.aws-key
 */
const AWS = Arr.join(["AKIA", "Z7XQ2JN4VBD3KPLM"], "");

/**
 * Time allowed for a scan, which starts the native detector with the full preset.
 * @hime5 h56m.test.presets-index.timeout
 */
const TIMEOUT = 120_000;

/** Lists the rule id of each finding. */
const rulesOf = Arr.map(({ rule }: Finding) => rule);

/** Scans text with the Betterleaks preset, optionally turning some rules off. */
const scan = (
  text: string,
  disabledRules: readonly string[] = [],
): Effect.Effect<readonly Finding[], H56mError> =>
  makeDetector({ extend: { path: betterleaks, disabledRules } }).pipe(
    Effect.flatMap((detector) => detector.scanText({ path: "src/a.ts", text })),
  );

/**
 * Checks that the preset file shipped with the package is the Betterleaks default config.
 * @hime5 h56m.test.presets-index.ships-the-betterleaks-defaults
 */
const shipsTheBetterleaksDefaults = Effect.gen(function* shipsTheBetterleaksDefaults() {
  const fileSystem = yield* FileSystem.FileSystem;
  const text = yield* fileSystem.readFileString(betterleaks);

  expect(text).toContain(`title = "betterleaks config"`);
});

/**
 * Checks that the preset finds a GitHub token and an AWS key in source code.
 * @hime5 h56m.test.presets-index.finds-known-secrets
 */
const findsKnownSecrets = Effect.gen(function* findsKnownSecrets() {
  const found = yield* scan(`const g = "${GITHUB}";\nconst a = "${AWS}";\n`);

  expect(rulesOf(found)).toStrictEqual(["github-pat", "aws-access-token"]);
});

/**
 * Checks that code without secrets yields no findings.
 * @hime5 h56m.test.presets-index.finds-nothing-in-plain-code
 */
const findsNothingInPlainCode = Effect.gen(function* findsNothingInPlainCode() {
  const found = yield* scan("export const answer = 42;\n");

  expect(found).toStrictEqual([]);
});

/**
 * Checks that a rule named in disabledRules stops reporting while the others still do.
 * @hime5 h56m.test.presets-index.turns-rules-off
 */
const turnsRulesOff = Effect.gen(function* turnsRulesOff() {
  const found = yield* scan(`const g = "${GITHUB}";\nconst a = "${AWS}";\n`, ["github-pat"]);

  expect(rulesOf(found)).toStrictEqual(["aws-access-token"]);
});

layer(nodeServicesLayer)("betterleaks preset", (it) => {
  it.effect("ships the Betterleaks defaults", () => shipsTheBetterleaksDefaults);

  it.effect("finds known secrets through h56m", () => findsKnownSecrets, TIMEOUT);

  it.effect("finds nothing in plain code", () => findsNothingInPlainCode, TIMEOUT);

  it.effect("turns rules off with disabledRules", () => turnsRulesOff, TIMEOUT);
});
