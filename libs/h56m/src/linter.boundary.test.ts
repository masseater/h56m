import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import { assertTrue, deepStrictEqual } from "@effect/vitest/utils";
import type { mergeOutcomes, installAll, defineTool } from "@r_masseater/vpa";
import { checkTool } from "@r_masseater/vpa/run";
import {
  Array as Arr,
  Effect,
  FileSystem,
  Option,
  Path,
  Record as Rec,
  String as Str,
  pipe,
} from "effect";
import type { Scope } from "effect";
import { ChildProcess, ChildProcessSpawner } from "effect/process";

import { commitsCheck, stagedCheck } from "./commits.ts";
import { definePlugin, defineRule, h56m, nativePlugin } from "./index.ts";
import { linter } from "./linter.ts";

type H56mSettings = (typeof linter)["settings"]["Type"];

type Outcome = ReturnType<typeof mergeOutcomes>;

type ToolError = Effect.Error<typeof installAll>;

type ToolServices = Effect.Services<
  ReturnType<NonNullable<Parameters<typeof defineTool>[0]["check"]>>
>;

/** @hime5 h56m.test.linter.token */
const TOKEN = Arr.join(["ghp", "4Fq8sLm2Zt9Wn6Rb1Yc3Xv7Hk5Pd0Ja8Qe2T"], "_");

/** @hime5 h56m.test.linter.leak */
const LEAK = `export const token = "${TOKEN}";\n`;

/** @hime5 h56m.test.linter.native-plugin */
const NATIVE = new URL("../test-plugin/Cargo.toml", import.meta.url).href;

/** @hime5 h56m.test.linter.native-timeout */
const NATIVE_TIMEOUT = 600_000;

/** @hime5 h56m.test.linter.one */
const ONE = 1;

/** @hime5 h56m.test.linter.timeout */
const TIMEOUT = 120_000;

/** @hime5 h56m.test.linter.identity */
const IDENTITY = [
  "-c",
  "user.name=h56m",
  "-c",
  "user.email=h56m@example.invalid",
  "-c",
  "commit.gpgsign=false",
];

/** @hime5 h56m.test.linter.files */
const FILES = {
  "src/a.ts": LEAK,
  "fixtures/b.ts": LEAK,
  "src/clean.ts": "export const answer = 42;\n",
  "src/marker.ts": `// ${Arr.join(["h56m-test", "secret-x"], "-")}\n`,
};

/** @hime5 h56m.test.linter.github */
const github = defineRule({
  meta: { description: "A GitHub personal access token" },
  regex: "ghp_[0-9a-zA-Z]{36}",
  keywords: ["ghp_"],
  confidence: "high",
});

/** @hime5 h56m.test.linter.local */
const local = definePlugin({ rules: { "github-pat": github } });

/** @hime5 h56m.test.linter.settings */
const SETTINGS: H56mSettings = {
  plugins: { local },
  rules: { "local/github-pat": "error" },
};

/** @hime5 h56m.test.linter.fixture-services */
type FixtureServices = ToolServices | Scope.Scope;

const gitIn = (
  root: string,
  args: readonly string[],
): Effect.Effect<string, never, ChildProcessSpawner.ChildProcessSpawner> =>
  Effect.gen(function* git() {
    const spawner = yield* ChildProcessSpawner.ChildProcessSpawner;
    const output = yield* spawner.string(
      ChildProcess.make("git", [...IDENTITY, ...args], { cwd: root, stdin: "ignore" }),
    );
    return Str.trim(output);
  }).pipe(Effect.orDie);

const writeFiles = (
  root: string,
  files: Readonly<Record<string, string>>,
): Effect.Effect<void, never, FileSystem.FileSystem | Path.Path> =>
  Effect.gen(function* write() {
    const fs = yield* FileSystem.FileSystem;
    const path = yield* Path.Path;
    yield* Effect.forEach(
      Rec.toEntries(files),
      ([file, text]) => {
        const target = path.join(root, file);
        return fs
          .makeDirectory(path.dirname(target), { recursive: true })
          .pipe(Effect.andThen(fs.writeFileString(target, text)));
      },
      { concurrency: 1, discard: true },
    );
  }).pipe(Effect.orDie);

const repository = (
  files: Readonly<Record<string, string>>,
): Effect.Effect<string, never, FixtureServices> =>
  Effect.gen(function* directory() {
    const fs = yield* FileSystem.FileSystem;
    const root = yield* fs.makeTempDirectoryScoped({ prefix: "h56m-linter-" }).pipe(Effect.orDie);
    yield* writeFiles(root, files);
    yield* gitIn(root, ["init", "-q", "-b", "main"]);
    return root;
  });

const checked = (
  root: string,
  settings: H56mSettings,
  given: readonly string[] = [],
): Effect.Effect<Outcome, ToolError, ToolServices> =>
  linter.check({ key: "h56m", root, configFiles: [], settings, arguments: given });

const filesOf = (outcome: Outcome): readonly string[] =>
  pipe(
    outcome.findings,
    Arr.map(({ file }) => file),
    Arr.sortBy(Str.Order),
  );

/** @hime5 h56m.test.linter.reports-secrets */
const reportsSecrets = Effect.gen(function* reportsSecrets() {
  const root = yield* repository(FILES);
  const outcome = yield* checked(root, SETTINGS);

  deepStrictEqual(filesOf(outcome), ["fixtures/b.ts", "src/a.ts"]);
  deepStrictEqual(
    pipe(
      outcome.findings,
      Arr.map(({ rule }) => rule),
      Arr.dedupe,
    ),
    ["local/github-pat"],
  );
  deepStrictEqual(outcome.rules, ONE);
});

/** @hime5 h56m.test.linter.folds-overrides-and-ignores */
const foldsOverridesAndIgnores = Effect.gen(function* foldsOverridesAndIgnores() {
  const root = yield* repository(FILES);
  const overridden = yield* checked(root, {
    ...SETTINGS,
    overrides: [{ files: ["fixtures/**"], rules: { "local/github-pat": "off" } }],
  });
  const ignored = yield* checked(root, { ...SETTINGS, ignores: ["src/**"] });

  deepStrictEqual(filesOf(overridden), ["src/a.ts"]);
  deepStrictEqual(filesOf(ignored), ["fixtures/b.ts"]);
});

/** @hime5 h56m.test.linter.skips-links-and-removed-files */
const skipsLinksAndRemovedFiles = Effect.gen(function* skipsLinksAndRemovedFiles() {
  const fs = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const root = yield* repository({ ...FILES, "removed.ts": LEAK });
  yield* Effect.orDie(fs.symlink("fixtures", path.join(root, "linked")));
  yield* Effect.orDie(fs.symlink("src/a.ts", path.join(root, "linked.ts")));
  yield* Effect.orDie(fs.symlink("nowhere", path.join(root, "broken")));
  yield* gitIn(root, ["add", "-A"]);
  yield* Effect.orDie(fs.remove(path.join(root, "removed.ts")));
  const outcome = yield* checked(root, SETTINGS);

  deepStrictEqual(filesOf(outcome), ["fixtures/b.ts", "src/a.ts"]);
});

const digestOf = (outcome: Outcome): string =>
  pipe(
    Arr.head(outcome.findings),
    Option.map(({ message }) => message),
    Option.flatMap((message) => Arr.last(Str.split(message, "sha256:"))),
    Option.getOrElse(() => ""),
  );

/** @hime5 h56m.test.linter.filters-and-ignores-digests */
const filtersAndIgnoresDigests = Effect.gen(function* filtersAndIgnoresDigests() {
  const root = yield* repository(FILES);
  const filtered = yield* checked(root, {
    ...SETTINGS,
    filter: 'matchesAny(attributes["path"], [`^fixtures/`])',
  });
  const first = yield* checked(root, SETTINGS);
  const known = yield* checked(root, { ...SETTINGS, ignoredSecrets: [digestOf(first)] });

  deepStrictEqual(filesOf(filtered), ["src/a.ts"]);
  deepStrictEqual(known.findings, []);
});

/** @hime5 h56m.test.linter.refuses-rules-it-does-not-know */
const refusesUnknownRules = Effect.gen(function* refusesUnknownRules() {
  const root = yield* repository(FILES);
  const error = yield* checked(root, { ...SETTINGS, rules: { "local/none": "error" } }).pipe(
    Effect.flip,
  );

  assertTrue(Str.includes("local/none")(error.message));
});

/** @hime5 h56m.test.linter.fails-without-rules */
const failsWithoutRules = Effect.gen(function* failsWithoutRules() {
  const root = yield* repository({ ...FILES, "vite.config.ts": "export default { h56m: {} };\n" });
  const error = yield* checkTool(h56m(), root).pipe(Effect.flip);

  assertTrue(Str.includes("0")(error.message));
});

/** @hime5 h56m.test.linter.runs-rust-rules */
const runsRustRules = Effect.gen(function* runsRustRules() {
  const root = yield* repository(FILES);
  const outcome = yield* checked(root, {
    plugins: { local, marker: nativePlugin(NATIVE) },
    rules: { "local/github-pat": "error", "marker/no-marker": "error" },
  });

  deepStrictEqual(
    pipe(
      outcome.findings,
      Arr.map(({ rule, file }) => `${file} ${rule}`),
      Arr.sortBy(Str.Order),
    ),
    [
      "fixtures/b.ts local/github-pat",
      "src/a.ts local/github-pat",
      "src/marker.ts marker/no-marker",
    ],
  );
});

/** @hime5 h56m.test.linter.scans-commits */
const scansCommits = Effect.gen(function* scansCommits() {
  const root = yield* repository({ "old.ts": LEAK });
  yield* gitIn(root, ["add", "-A"]);
  yield* gitIn(root, ["commit", "-q", "-m", "old"]);
  yield* writeFiles(root, { "new.ts": LEAK });
  yield* gitIn(root, ["add", "-A"]);
  yield* gitIn(root, ["commit", "-q", "-m", "new"]);
  const outcome = yield* commitsCheck({
    key: "h56m",
    root,
    configFiles: [],
    settings: SETTINGS,
    arguments: ["HEAD~1..HEAD"],
  });

  deepStrictEqual(filesOf(outcome), ["new.ts"]);
  deepStrictEqual([outcome.commits, outcome.rules], [ONE, ONE]);
});

/** @hime5 h56m.test.linter.scans-staged */
const scansStaged = Effect.gen(function* scansStaged() {
  const root = yield* repository({ "old.ts": LEAK });
  yield* gitIn(root, ["add", "-A"]);
  yield* gitIn(root, ["commit", "-q", "-m", "old"]);
  yield* writeFiles(root, { "staged.ts": LEAK, "loose.ts": LEAK });
  yield* gitIn(root, ["add", "staged.ts"]);
  const outcome = yield* stagedCheck({
    key: "h56m",
    root,
    configFiles: [],
    settings: SETTINGS,
    arguments: [],
  });

  deepStrictEqual(filesOf(outcome), ["staged.ts"]);
});

layer(nodeServicesLayer)("h56m linter", (it) => {
  it.effect(
    "reports a secret under the id of the rule",
    () => reportsSecrets.pipe(Effect.scoped),
    TIMEOUT,
  );

  it.effect(
    "reads each tracked file once and skips links and removed files",
    () => skipsLinksAndRemovedFiles.pipe(Effect.scoped),
    TIMEOUT,
  );

  it.effect(
    "folds overrides and ignores",
    () => foldsOverridesAndIgnores.pipe(Effect.scoped),
    TIMEOUT,
  );

  it.effect(
    "filters findings and ignores known digests",
    () => filtersAndIgnoresDigests.pipe(Effect.scoped),
    TIMEOUT,
  );

  it.effect(
    "refuses a rule id no plugin has",
    () => refusesUnknownRules.pipe(Effect.scoped),
    TIMEOUT,
  );

  it.effect("fails when no rule is enabled", () => failsWithoutRules.pipe(Effect.scoped), TIMEOUT);

  it.effect(
    "runs a rule written in Rust next to the data rules",
    () => runsRustRules.pipe(Effect.scoped),
    NATIVE_TIMEOUT,
  );

  it.effect("scans the staged changes", () => scansStaged.pipe(Effect.scoped), TIMEOUT);

  it.effect("scans the commits of a range", () => scansCommits.pipe(Effect.scoped), TIMEOUT);
});
