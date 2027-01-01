import { inspect } from "node:util";

import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import { Array as Arr, Effect, Record as Rec, Redacted, Schema, String as Str, pipe } from "effect";
import { expect } from "vite-plus/test";

import { H56mError } from "#/errors.ts";
import { TOKEN } from "#/repository.test.fixture.ts";

import type { Chosen } from "./engine.ts";
import { chosenIn, makeDetector } from "./index.ts";
import type { Finding } from "./index.ts";

/** @hime5 h56m.test.detector.watashi */
const WATASHI = "wt_abcdefghij0123456789";

/** @hime5 h56m.test.detector.watashi-rule */
const WATASHI_RULE: Chosen = {
  id: "watashi-token",
  rule: {
    meta: { description: "A watashi token" },
    regex: String.raw`\b(wt_[A-Za-z0-9]{20})\b`,
    keywords: ["wt_"],
  },
};

/** @hime5 h56m.test.detector.github-rule */
const GITHUB_RULE: Chosen = {
  id: "github-pat",
  rule: {
    meta: { description: "Uncovered a GitHub Personal Access Token" },
    regex: "ghp_[0-9a-zA-Z]{36}",
    keywords: ["ghp_"],
  },
};

/** @hime5 h56m.test.detector.preset */
const PRESET: readonly Chosen[] = [GITHUB_RULE];

/** @hime5 h56m.test.detector.assigned */
const ASSIGNED = `const t = "${TOKEN}";\n`;

/** @hime5 h56m.test.detector.both */
const BOTH = `${TOKEN}\n${WATASHI}\n`;

const rulesOf = Arr.map(({ rule }: Finding) => rule);

const pathsOf = Arr.map(({ path }: Finding) => path);

const scanned = (text: string): Effect.Effect<readonly Finding[], H56mError> =>
  makeDetector({ rules: PRESET }).pipe(
    Effect.flatMap((detector) => detector.scanText({ path: "a.ts", text })),
  );

const onlyFinding = (text: string): Effect.Effect<Finding> =>
  scanned(text).pipe(Effect.map(Arr.head), Effect.flatMap(Effect.fromOption), Effect.orDie);

/** @hime5 h56m.test.detector.uses-upstream-rules */
const usesUpstreamRules = Effect.gen(function* usesUpstreamRules() {
  const finding = yield* onlyFinding(ASSIGNED);

  expect(finding).toMatchObject({
    rule: "github-pat",
    path: "a.ts",
    line: 1,
    column: 12,
    endLine: 1,
    endColumn: 51,
    confidence: "medium",
    encoded: false,
  });
  expect(Redacted.value(finding.secret)).toBe(TOKEN);
  expect(finding).not.toHaveProperty("commit");
  expect(finding.digest).toMatch(/^[0-9a-f]{64}$/u);
});

const jsonOf = Schema.encodeEffect(Schema.fromJsonString(Schema.Unknown));

/** @hime5 h56m.test.detector.hides-the-value */
const hidesTheValue = Effect.gen(function* hidesTheValue() {
  const finding = yield* onlyFinding(ASSIGNED);
  const json = yield* jsonOf(finding);

  for (const text of [inspect(finding), json]) {
    expect(text).toContain("<redacted>");
    expect(text).not.toContain(TOKEN);
  }
});

/** @hime5 h56m.test.detector.finds-nothing-in-plain-text */
const findsNothingInPlainText = Effect.gen(function* findsNothingInPlainText() {
  const found = yield* scanned("const answer = 42;\n");

  expect(found).toStrictEqual([]);
});

/** @hime5 h56m.test.detector.many */
const MANY = 84_000;

/** @hime5 h56m.test.detector.returns-every-finding */
const returnsEveryFinding = Effect.gen(function* returnsEveryFinding() {
  const found = yield* scanned(Str.repeat(MANY)(ASSIGNED));

  expect(found).toHaveLength(MANY);
});

/** @hime5 h56m.test.detector.adds-configured-rules */
const addsConfiguredRules = Effect.gen(function* addsConfiguredRules() {
  const detector = yield* makeDetector({ rules: [...PRESET, WATASHI_RULE] });
  const found = yield* detector.scanText({ path: "chat.md", text: BOTH });

  expect(rulesOf(found)).toStrictEqual(["github-pat", "watashi-token"]);
});

/** @hime5 h56m.test.detector.drops-upstream-rules */
const dropsUpstreamRules = Effect.gen(function* dropsUpstreamRules() {
  const detector = yield* makeDetector({ rules: [WATASHI_RULE] });
  const found = yield* detector.scanText({ path: "chat.md", text: BOTH });

  expect(rulesOf(found)).toStrictEqual(["watashi-token"]);
});

/** @hime5 h56m.test.detector.skips-ignored-digests */
const skipsIgnoredDigests = Effect.gen(function* skipsIgnoredDigests() {
  const { digest } = yield* onlyFinding(ASSIGNED);
  const detector = yield* makeDetector({ rules: PRESET, ignoredSecrets: [digest] });
  const found = yield* detector.scanText({ path: "a.ts", text: ASSIGNED });

  expect(found).toStrictEqual([]);
});

/** @hime5 h56m.test.detector.filters-by-path */
const filtersByPath = Effect.gen(function* filtersByPath() {
  const detector = yield* makeDetector({
    rules: PRESET,
    filter: 'matchesAny(attributes["path"], [`^fixtures/`])',
  });
  const inFixtures = yield* detector.scanText({ path: "fixtures/a.ts", text: ASSIGNED });
  const inSource = yield* detector.scanText({ path: "src/a.ts", text: ASSIGNED });

  expect(pathsOf([...inFixtures, ...inSource])).toStrictEqual(["src/a.ts"]);
});

/** @hime5 h56m.test.detector.rejects-invalid-rules */
const rejectsInvalidRules = Effect.gen(function* rejectsInvalidRules() {
  const error = yield* Effect.flip(
    makeDetector({ rules: [{ id: "bad", rule: { meta: { description: "bad" }, regex: "(" } }] }),
  );

  expect(error).toBeInstanceOf(H56mError);
});

/** @hime5 h56m.test.detector.rejects-unknown-fields */
const rejectsUnknownFields = Effect.gen(function* rejectsUnknownFields() {
  const misspelled = { ...GITHUB_RULE.rule, filters: "true" };
  const error = yield* Effect.flip(makeDetector({ rules: [{ id: "bad", rule: misspelled }] }));

  expect(error.message).toContain("unknown field `filters`");
});

/** @hime5 h56m.test.detector.rejects-an-endless-depth */
const rejectsAnEndlessDepth = Effect.gen(function* rejectsAnEndlessDepth() {
  const error = yield* Effect.flip(
    makeDetector({ rules: PRESET, maxDecodeDepth: Number.POSITIVE_INFINITY }),
  );

  expect(error).toBeInstanceOf(H56mError);
});

const picked = (id: string): readonly Chosen[] =>
  pipe(
    chosenIn("local", { rules: { "github-pat": GITHUB_RULE.rule } }),
    Arr.filter((chosen) => chosen.id === id),
  );

/** @hime5 h56m.test.detector.fails-without-rules */
const failsWithoutRules = Effect.gen(function* failsWithoutRules() {
  const refusals = yield* Effect.forEach(
    [[], picked("github-pat")],
    (rules) => Effect.flip(makeDetector({ rules })),
    { concurrency: 1 },
  );

  expect(refusals).toMatchObject([
    { _tag: "H56mError", message: "h56m: 有効なルールが 0 個" },
    { _tag: "H56mError", message: "h56m: 有効なルールが 0 個" },
  ]);
});

/** @hime5 h56m.test.detector.scans-with-a-picked-rule */
const scansWithAPickedRule = Effect.gen(function* scansWithAPickedRule() {
  const detector = yield* makeDetector({ rules: picked("local/github-pat") });
  const found = yield* detector.scanText({ path: "a.ts", text: ASSIGNED });

  expect(rulesOf(found)).toStrictEqual(["local/github-pat"]);
});

/** @hime5 h56m.test.detector.scans-text-alone */
const scansTextAlone = Effect.gen(function* scansTextAlone() {
  const detector = yield* makeDetector({ rules: PRESET });

  expect(Rec.keys(detector)).toStrictEqual(["scanText"]);
});

layer(nodeServicesLayer)("scanning text", (it) => {
  it.effect("uses the rules it is given", () => usesUpstreamRules);

  it.effect("hides the value when a finding is printed", () => hidesTheValue);

  it.effect("finds nothing in plain text", () => findsNothingInPlainText);

  it.effect("returns every finding of a text with very many", () => returnsEveryFinding);

  it.effect("scans with every rule it is given", () => addsConfiguredRules);

  it.effect("has only the rules it is given", () => dropsUpstreamRules);

  it.effect("skips ignored digests", () => skipsIgnoredDigests);

  it.effect("filters by path", () => filtersByPath);
});

layer(nodeServicesLayer)("building a detector", (it) => {
  it.effect("offers the scan of a text and no other", () => scansTextAlone);

  it.effect("rejects an invalid rule", () => rejectsInvalidRules);

  it.effect("rejects a field that rules do not have", () => rejectsUnknownFields);

  it.effect("rejects a depth without an end", () => rejectsAnEndlessDepth);

  it.effect("fails without a rule, also when an id lacks its plugin", () => failsWithoutRules);

  it.effect("takes a rule picked by its id", () => scansWithAPickedRule);
});
