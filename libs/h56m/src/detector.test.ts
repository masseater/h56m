import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import { Array as Arr, Effect } from "effect";
import { expect } from "vite-plus/test";

import type { Finding } from "#/config/index.ts";
import { H56mError } from "#/errors.ts";

import { makeDetector } from "./index.ts";
import { TOKEN, commit, emptyRepository, git, write } from "./repository.test.support.ts";

/**
 * Fake token matching the custom rule, used to show configured rules find their own secrets.
 * @hime5 h56m.test.detector.watashi
 */
const WATASHI = "wt_abcdefghij0123456789";

/**
 * A custom rule added beside or instead of the preset in the configured-rule cases.
 * @hime5 h56m.test.detector.watashi-rule
 */
const WATASHI_RULE = {
  id: "watashi-token",
  regex: String.raw`\b(wt_[A-Za-z0-9]{20})\b`,
  keywords: ["wt_"],
};

/**
 * Fixture preset of upstream rules the detector extends.
 * @hime5 h56m.test.detector.preset
 */
const PRESET = { path: `${import.meta.dirname}/../native/core/tests/fixtures/preset.toml` };

/**
 * Source line that assigns a GitHub token, the secret most cases expect to find.
 * @hime5 h56m.test.detector.assigned
 */
const ASSIGNED = `const t = "${TOKEN}";\n`;

/**
 * Text holding both the GitHub token and the custom token, so each rule source can be told apart.
 * @hime5 h56m.test.detector.both
 */
const BOTH = `${TOKEN}\n${WATASHI}\n`;

/**
 * Time allowed per case, since building the native detector and git repositories is slow.
 * @hime5 h56m.test.detector.timeout
 */
const TIMEOUT = 120_000;

/** Lists the rule that produced each finding. */
const rulesOf = Arr.map(({ rule }: Finding) => rule);

/** Lists the file each finding was reported in. */
const pathsOf = Arr.map(({ path }: Finding) => path);

/** Scans text in one file with a detector that extends the fixture preset. */
const scanned = (text: string): Effect.Effect<readonly Finding[], H56mError> =>
  makeDetector({ extend: PRESET }).pipe(
    Effect.flatMap((detector) => detector.scanText({ path: "a.ts", text })),
  );

/** First finding in the text, dying when there is none. */
const onlyFinding = (text: string): Effect.Effect<Finding> =>
  scanned(text).pipe(Effect.map(Arr.head), Effect.flatMap(Effect.fromOption), Effect.orDie);

/**
 * Checks that a preset rule finds the GitHub token with its location, confidence and digest but no
 * commit.
 * @hime5 h56m.test.detector.uses-upstream-rules
 */
const usesUpstreamRules = Effect.gen(function* usesUpstreamRules() {
  const finding = yield* onlyFinding(ASSIGNED);

  expect(finding).toMatchObject({
    rule: "github-pat",
    path: "a.ts",
    line: 1,
    column: 12,
    endLine: 1,
    endColumn: 51,
    secret: TOKEN,
    confidence: "medium",
    encoded: false,
  });
  expect(finding).not.toHaveProperty("commit");
  expect(finding.digest).toMatch(/^[0-9a-f]{64}$/u);
});

/**
 * Checks that ordinary code produces no findings.
 * @hime5 h56m.test.detector.finds-nothing-in-plain-text
 */
const findsNothingInPlainText = Effect.gen(function* findsNothingInPlainText() {
  const found = yield* scanned("const answer = 42;\n");

  expect(found).toStrictEqual([]);
});

/**
 * Checks that configured rules run beside the extended preset.
 * @hime5 h56m.test.detector.adds-configured-rules
 */
const addsConfiguredRules = Effect.gen(function* addsConfiguredRules() {
  const detector = yield* makeDetector({ extend: PRESET, rules: [WATASHI_RULE] });
  const found = yield* detector.scanText({ path: "chat.md", text: BOTH });

  expect(rulesOf(found)).toStrictEqual(["github-pat", "watashi-token"]);
});

/**
 * Checks that without an extended preset only configured rules run.
 * @hime5 h56m.test.detector.drops-upstream-rules
 */
const dropsUpstreamRules = Effect.gen(function* dropsUpstreamRules() {
  const detector = yield* makeDetector({ rules: [WATASHI_RULE] });
  const found = yield* detector.scanText({ path: "chat.md", text: BOTH });

  expect(rulesOf(found)).toStrictEqual(["watashi-token"]);
});

/**
 * Checks that a finding whose digest is ignored is not reported.
 * @hime5 h56m.test.detector.skips-ignored-digests
 */
const skipsIgnoredDigests = Effect.gen(function* skipsIgnoredDigests() {
  const { digest } = yield* onlyFinding(ASSIGNED);
  const detector = yield* makeDetector({ extend: PRESET, ignoredSecrets: [digest] });
  const found = yield* detector.scanText({ path: "a.ts", text: ASSIGNED });

  expect(found).toStrictEqual([]);
});

/**
 * Checks that a filter expression on the path drops findings under fixtures.
 * @hime5 h56m.test.detector.filters-by-path
 */
const filtersByPath = Effect.gen(function* filtersByPath() {
  const detector = yield* makeDetector({
    extend: PRESET,
    filter: 'matchesAny(attributes["path"], [`^fixtures/`])',
  });
  const inFixtures = yield* detector.scanText({ path: "fixtures/a.ts", text: ASSIGNED });
  const inSource = yield* detector.scanText({ path: "src/a.ts", text: ASSIGNED });

  expect(pathsOf([...inFixtures, ...inSource])).toStrictEqual(["src/a.ts"]);
});

/**
 * Checks that a rule with a broken regex fails detector creation.
 * @hime5 h56m.test.detector.rejects-invalid-rules
 */
const rejectsInvalidRules = Effect.gen(function* rejectsInvalidRules() {
  const error = yield* Effect.flip(makeDetector({ rules: [{ id: "bad", regex: "(" }] }));

  expect(error).toBeInstanceOf(H56mError);
});

/**
 * Checks that a staged scan reports only files added to the index.
 * @hime5 h56m.test.detector.scans-staged-changes
 */
const scansStagedChanges = Effect.gen(function* scansStagedChanges() {
  const root = yield* emptyRepository;
  yield* write(root, { "staged.ts": ASSIGNED, "unstaged.ts": ASSIGNED });
  yield* git(root, ["add", "staged.ts"]);
  const detector = yield* makeDetector({ extend: PRESET });
  const found = yield* detector.scanGit({ root, source: { type: "staged" } });

  expect(pathsOf(found)).toStrictEqual(["staged.ts"]);
}).pipe(Effect.scoped);

/**
 * Checks that history scans respect bases, a full history scan sees every commit, and a snapshot
 * sees one tree.
 * @hime5 h56m.test.detector.scans-history-and-trees
 */
const scansHistoryAndTrees = Effect.gen(function* scansHistoryAndTrees() {
  const root = yield* emptyRepository;
  const base = yield* commit(root, { "old.ts": ASSIGNED });
  const head = yield* commit(root, { "new.ts": ASSIGNED });
  const detector = yield* makeDetector({ extend: PRESET });
  const after = yield* detector.scanGit({
    root,
    source: { type: "history", bases: ["origin/main", base], head: "HEAD" },
  });
  const all = yield* detector.scanGit({ root, source: { type: "history", head: "HEAD" } });
  const tree = yield* detector.scanGit({ root, source: { type: "snapshot", revision: base } });

  expect(after).toMatchObject([{ path: "new.ts", commit: head }]);
  expect(pathsOf(all)).toStrictEqual(["new.ts", "old.ts"]);
  expect(pathsOf(tree)).toStrictEqual(["old.ts"]);
}).pipe(Effect.scoped);

/**
 * Checks that scanning a revision that does not exist fails.
 * @hime5 h56m.test.detector.rejects-unknown-revisions
 */
const rejectsUnknownRevisions = Effect.gen(function* rejectsUnknownRevisions() {
  const root = yield* emptyRepository;
  yield* commit(root, { "a.ts": "export const a = 1;\n" });
  const detector = yield* makeDetector({ extend: PRESET });
  const error = yield* Effect.flip(
    detector.scanGit({ root, source: { type: "snapshot", revision: "no-such-branch" } }),
  );

  expect(error).toBeInstanceOf(H56mError);
}).pipe(Effect.scoped);

layer(nodeServicesLayer)("scanning text", (it) => {
  it.effect("uses the rules of the extended preset", () => usesUpstreamRules, TIMEOUT);

  it.effect("finds nothing in plain text", () => findsNothingInPlainText, TIMEOUT);

  it.effect("adds configured rules to the preset", () => addsConfiguredRules, TIMEOUT);

  it.effect("has no rules without a preset", () => dropsUpstreamRules, TIMEOUT);

  it.effect("skips ignored digests", () => skipsIgnoredDigests, TIMEOUT);

  it.effect("filters by path", () => filtersByPath, TIMEOUT);

  it.effect("rejects an invalid rule", () => rejectsInvalidRules, TIMEOUT);
});

layer(nodeServicesLayer)("scanning git", (it) => {
  it.effect("scans only staged changes", () => scansStagedChanges, TIMEOUT);

  it.effect("scans history after a base and a tree", () => scansHistoryAndTrees, TIMEOUT);

  it.effect("rejects an unknown revision", () => rejectsUnknownRevisions, TIMEOUT);
});
