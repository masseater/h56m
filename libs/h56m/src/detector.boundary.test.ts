import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import {
  Array as Arr,
  Effect,
  FileSystem,
  Function as Fn,
  Path,
  Record as Rec,
  String as Str,
} from "effect";
import type { PlatformError, Scope } from "effect";
import { ChildProcess, ChildProcessSpawner } from "effect/process";
import { expect } from "vite-plus/test";

import { H56mError } from "#/errors.ts";
import type { Finding } from "#/finding.ts";

import { makeDetector } from "./detector-entry.ts";
import type { Chosen } from "./engine.ts";

/** @hime5 h56m.test.repository.data-first-arity */
const DATA_FIRST_ARITY = 2;

/** @hime5 h56m.test.repository.token */
const TOKEN = Arr.join(["ghp", "4Fq8sLm2Zt9Wn6Rb1Yc3Xv7Hk5Pd0Ja8Qe2T"], "_");

/** @hime5 h56m.test.repository.repository-services */
type RepositoryServices =
  | ChildProcessSpawner.ChildProcessSpawner
  | FileSystem.FileSystem
  | Path.Path;

/** @hime5 h56m.test.repository.files */
type Files = Readonly<Record<string, string>>;

type Repository<Success> = Effect.Effect<Success, PlatformError.PlatformError, RepositoryServices>;

/** @hime5 h56m.test.repository.identity */
const IDENTITY = [
  "-c",
  "user.name=h56m",
  "-c",
  "user.email=h56m@example.invalid",
  "-c",
  "commit.gpgsign=false",
];

const gitIn = (root: string, args: readonly string[]): Repository<string> =>
  Effect.gen(function* run() {
    const spawner = yield* ChildProcessSpawner.ChildProcessSpawner;
    const output = yield* spawner.string(
      ChildProcess.make("git", [...IDENTITY, ...args], { cwd: root, stdin: "ignore" }),
    );
    return Str.trim(output);
  });

const writeIn = (root: string, files: Files): Repository<void> =>
  Effect.gen(function* writeAll() {
    const fileSystem = yield* FileSystem.FileSystem;
    const path = yield* Path.Path;
    yield* Effect.forEach(
      Rec.toEntries(files),
      ([name, text]) => fileSystem.writeFileString(path.join(root, name), text),
      { concurrency: 1, discard: true },
    );
  });

const commitIn = (root: string, files: Files): Repository<string> =>
  writeIn(root, files).pipe(
    Effect.andThen(gitIn(root, ["add", "-A"])),
    Effect.andThen(gitIn(root, ["commit", "-q", "-m", "change"])),
    Effect.andThen(gitIn(root, ["rev-parse", "HEAD"])),
  );

const git: {
  (args: readonly string[]): (root: string) => Repository<string>;
  (root: string, args: readonly string[]): Repository<string>;
} = Fn.dual(DATA_FIRST_ARITY, gitIn);

const write: {
  (files: Files): (root: string) => Repository<void>;
  (root: string, files: Files): Repository<void>;
} = Fn.dual(DATA_FIRST_ARITY, writeIn);

const commit: {
  (files: Files): (root: string) => Repository<string>;
  (root: string, files: Files): Repository<string>;
} = Fn.dual(DATA_FIRST_ARITY, commitIn);

/** @hime5 h56m.test.repository.empty-repository */
const emptyRepository: Effect.Effect<
  string,
  PlatformError.PlatformError,
  RepositoryServices | Scope.Scope
> = Effect.gen(function* emptyRepository() {
  const fileSystem = yield* FileSystem.FileSystem;
  const root = yield* fileSystem.makeTempDirectoryScoped({ prefix: "h56m-" });
  yield* gitIn(root, ["init", "-q", "-b", "main"]);
  return root;
});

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

/** @hime5 h56m.test.detector.timeout */
const TIMEOUT = 120_000;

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
    secret: TOKEN,
    confidence: "medium",
    encoded: false,
  });
  expect(finding).not.toHaveProperty("commit");
  expect(finding.digest).toMatch(/^[0-9a-f]{64}$/u);
});

/** @hime5 h56m.test.detector.finds-nothing-in-plain-text */
const findsNothingInPlainText = Effect.gen(function* findsNothingInPlainText() {
  const found = yield* scanned("const answer = 42;\n");

  expect(found).toStrictEqual([]);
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

/** @hime5 h56m.test.detector.scans-staged-changes */
const scansStagedChanges = Effect.gen(function* scansStagedChanges() {
  const root = yield* emptyRepository;
  yield* write(root, { "staged.ts": ASSIGNED, "unstaged.ts": ASSIGNED });
  yield* git(root, ["add", "staged.ts"]);
  const detector = yield* makeDetector({ rules: PRESET });
  const found = yield* detector.scanGit({ root, source: { type: "staged" } });

  expect(pathsOf(found)).toStrictEqual(["staged.ts"]);
}).pipe(Effect.scoped);

/** @hime5 h56m.test.detector.scans-history-and-trees */
const scansHistoryAndTrees = Effect.gen(function* scansHistoryAndTrees() {
  const root = yield* emptyRepository;
  const base = yield* commit(root, { "old.ts": ASSIGNED });
  const head = yield* commit(root, { "new.ts": ASSIGNED });
  const detector = yield* makeDetector({ rules: PRESET });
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

/** @hime5 h56m.test.detector.rejects-unknown-revisions */
const rejectsUnknownRevisions = Effect.gen(function* rejectsUnknownRevisions() {
  const root = yield* emptyRepository;
  yield* commit(root, { "a.ts": "export const a = 1;\n" });
  const detector = yield* makeDetector({ rules: PRESET });
  const error = yield* Effect.flip(
    detector.scanGit({ root, source: { type: "snapshot", revision: "no-such-branch" } }),
  );

  expect(error).toBeInstanceOf(H56mError);
}).pipe(Effect.scoped);

layer(nodeServicesLayer)("scanning text", (it) => {
  it.effect("uses the rules it is given", () => usesUpstreamRules, TIMEOUT);

  it.effect("finds nothing in plain text", () => findsNothingInPlainText, TIMEOUT);

  it.effect("scans with every rule it is given", () => addsConfiguredRules, TIMEOUT);

  it.effect("has only the rules it is given", () => dropsUpstreamRules, TIMEOUT);

  it.effect("skips ignored digests", () => skipsIgnoredDigests, TIMEOUT);

  it.effect("filters by path", () => filtersByPath, TIMEOUT);

  it.effect("rejects an invalid rule", () => rejectsInvalidRules, TIMEOUT);
});

layer(nodeServicesLayer)("scanning git", (it) => {
  it.effect("scans only staged changes", () => scansStagedChanges, TIMEOUT);

  it.effect("scans history after a base and a tree", () => scansHistoryAndTrees, TIMEOUT);

  it.effect("rejects an unknown revision", () => rejectsUnknownRevisions, TIMEOUT);
});
