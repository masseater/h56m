import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import { assertTrue, deepStrictEqual } from "@effect/vitest/utils";
import { run } from "@r_masseater/node-repo/process";
import {
  Array as Arr,
  Effect,
  FileSystem,
  Path,
  Predicate,
  Record as Rec,
  String as Str,
  pipe,
} from "effect";

import { commitsCheck, stagedCheck } from "./commits.ts";
import { definePlugin, defineRule, nativePlugin } from "./index.ts";
import { linter } from "./linter.ts";
import { IDENTITY, LEAK, TOKEN } from "./repository.test.fixture.ts";
import type { Files, FixtureServices } from "./repository.test.fixture.ts";
import type { Outcome, ToolError } from "./tool.ts";

type H56mSettings = (typeof linter)["settings"]["Type"];

/** @hime5 h56m.test.commits.one */
const ONE = 1;

/** @hime5 h56m.test.commits.two */
const TWO = 2;

/** @hime5 h56m.test.commits.twelve */
const TWELVE = 12;

/** @hime5 h56m.test.commits.native-plugin */
const NATIVE = new URL("../test-plugin/Cargo.toml", import.meta.url).href;

/** @hime5 h56m.test.commits.known-token */
const KNOWN = Arr.join(["ghp", "7Hk5Pd0Ja8Qe2T4Fq8sLm2Zt9Wn6Rb1Yc3Xv"], "_");

/** @hime5 h56m.test.commits.known-digest */
const KNOWN_DIGEST = "7029d9104f77b220d8703720d5c0d5b0ef81d4d4fcb7439127dd824d6ed94f96";

/** @hime5 h56m.test.commits.marker */
const MARKER = Arr.join(["h56m-test", "secret-x"], "-");

/** @hime5 h56m.test.commits.development-digest */
const DEVELOPMENT_DIGEST = "d96f27d161869833b949a8c4c01fb600598175ab18eaa3c482210e29d782572c";

/** @hime5 h56m.test.commits.files */
const FILES: Files = {
  "certs/development.p12": "development key\n",
  "certs/production.pfx": "production key\n",
  "src/a.ts": LEAK,
  "fixtures/b.ts": LEAK,
  "src/known.ts": `export const known = "${KNOWN}";\n`,
  "src/marker.ts": `export const x = 1;\n// ${MARKER} ${MARKER}\n`,
};

/** @hime5 h56m.test.commits.github */
const github = defineRule({
  meta: { description: "A GitHub personal access token" },
  regex: "ghp_[0-9a-zA-Z]{36}",
  keywords: ["ghp_"],
  specificity: 2,
});

/** @hime5 h56m.test.commits.any-token */
const anyToken = defineRule({
  meta: { description: "Any token" },
  regex: "[a-z]{3}_[0-9a-zA-Z]{36}",
});

/** @hime5 h56m.test.commits.outside-fixtures */
const outsideFixtures = defineRule({
  meta: { description: "A token outside fixtures" },
  regex: "ghp_[0-9a-zA-Z]{36}",
  prefilter: 'attributes["path"] startsWith "fixtures/"',
});

/** @hime5 h56m.test.commits.pair */
const pair = defineRule({
  meta: { description: "A constant that holds a token" },
  regex: "export const token",
  components: [{ rule: github, within: "1L" }],
});

/** @hime5 h56m.test.commits.key-file */
const keyFile = defineRule({
  meta: { description: "A key file" },
  path: String.raw`\.(?:p12|pfx)$`,
});

/** @hime5 h56m.test.commits.local */
const local = definePlugin({
  rules: {
    "any-token": anyToken,
    github,
    "key-file": keyFile,
    "outside-fixtures": outsideFixtures,
    pair,
  },
});

/** @hime5 h56m.test.commits.again */
const again = definePlugin({ rules: { github } });

/** @hime5 h56m.test.commits.settings */
const SETTINGS: H56mSettings = { plugins: { local }, rules: { "local/github": "error" } };

/** @hime5 h56m.test.commits.case */
interface Case {
  readonly name: string;
  readonly settings: H56mSettings;
  readonly expected: readonly string[];
}

/** @hime5 h56m.test.commits.cases */
const CASES: readonly Case[] = [
  {
    name: "the filter and the ignored secrets of a preset",
    settings: {
      extends: [
        {
          ...SETTINGS,
          filter: 'attributes["path"] startsWith "fixtures/"',
          ignoredSecrets: [KNOWN_DIGEST],
        },
      ],
    },
    expected: ["src/a.ts:1 local/github"],
  },
  {
    name: "a rule that is off for some files and would hide another rule there",
    settings: {
      plugins: { local },
      rules: { "local/any-token": "error", "local/github": "error" },
      overrides: [{ files: ["fixtures/**"], rules: { "local/github": "off" } }],
    },
    expected: [
      "fixtures/b.ts:1 local/any-token",
      "src/a.ts:1 local/github",
      "src/known.ts:1 local/github",
    ],
  },
  {
    name: "a prefilter next to a rule without one",
    settings: {
      plugins: { local },
      rules: { "local/any-token": "error", "local/outside-fixtures": "error" },
      ignores: ["src/known.ts"],
    },
    expected: [
      "fixtures/b.ts:1 local/any-token",
      "src/a.ts:1 local/any-token",
      "src/a.ts:1 local/outside-fixtures",
    ],
  },
  {
    name: "a component that is not on itself",
    settings: { plugins: { local }, rules: { "local/pair": "error" } },
    expected: ["fixtures/b.ts:1 local/pair", "src/a.ts:1 local/pair"],
  },
  {
    name: "one rule under two names",
    settings: {
      plugins: { local, again },
      rules: { "local/github": "error", "again/github": "error" },
      ignores: ["fixtures/**", "src/known.ts"],
    },
    expected: ["src/a.ts:1 again/github", "src/a.ts:1 local/github"],
  },
  {
    name: "a key file found by its name next to an ignored one",
    settings: {
      plugins: { local },
      rules: { "local/key-file": "error" },
      ignoredSecrets: [DEVELOPMENT_DIGEST],
    },
    expected: ["certs/production.pfx:1 local/key-file"],
  },
  {
    name: "a rule written in Rust",
    settings: {
      plugins: { local, marker: nativePlugin(NATIVE) },
      rules: { "local/github": "error", "marker/no-marker": "error" },
      ignores: ["fixtures/**", "src/known.ts"],
    },
    expected: [
      "src/a.ts:1 local/github",
      "src/marker.ts:2 marker/no-marker",
      "src/marker.ts:2 marker/no-marker",
    ],
  },
];

const gitIn = (
  root: string,
  args: readonly string[],
): Effect.Effect<string, never, FixtureServices> =>
  run("git", [...IDENTITY, ...args], { cwd: root }).pipe(Effect.orDie);

const writeFiles = (root: string, files: Files): Effect.Effect<void, never, FixtureServices> =>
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

const emptyDirectory: Effect.Effect<string, never, FixtureServices> = Effect.gen(
  function* directory() {
    const fs = yield* FileSystem.FileSystem;
    return yield* fs.makeTempDirectoryScoped({ prefix: "h56m-test-" });
  },
).pipe(Effect.orDie);

const repository = (files: Files): Effect.Effect<string, never, FixtureServices> =>
  Effect.gen(function* create() {
    const root = yield* emptyDirectory;
    yield* writeFiles(root, files);
    yield* gitIn(root, ["init", "-q", "-b", "main"]);
    return root;
  });

const commitFiles = (root: string, files: Files): Effect.Effect<string, never, FixtureServices> =>
  Effect.gen(function* commit() {
    yield* writeFiles(root, files);
    yield* gitIn(root, ["add", "-A"]);
    yield* gitIn(root, ["commit", "-q", "--allow-empty", "-m", "a commit"]);
    return yield* gitIn(root, ["rev-parse", "HEAD"]);
  });

const contextOf = (
  root: string,
  settings: H56mSettings,
  given: readonly string[] = [],
): Parameters<typeof commitsCheck>[0] => ({
  key: "h56m",
  root,
  configFiles: [],
  settings,
  arguments: given,
});

const linesOf = (outcome: Outcome): readonly string[] =>
  pipe(
    outcome.findings,
    Arr.map(({ file, line, rule }) => `${file}:${String(line)} ${rule}`),
    Arr.sortBy(Str.Order),
  );

const agrees = ({ settings, expected }: Case): Effect.Effect<void, ToolError, FixtureServices> =>
  Effect.gen(function* agree() {
    const root = yield* repository({ ".gitignore": "node_modules\n" });
    const base = yield* commitFiles(root, {});
    const added = yield* commitFiles(root, FILES);
    const files = yield* linter.check(contextOf(root, settings));
    const repeated = yield* linter.check(contextOf(root, settings));
    const commits = yield* commitsCheck(contextOf(root, settings, [`${base}..${added}`]));
    yield* gitIn(root, ["reset", "-q", "--soft", base]);
    const staged = yield* stagedCheck(contextOf(root, settings));

    deepStrictEqual(
      {
        files: linesOf(files),
        repeated: linesOf(repeated),
        commits: linesOf(commits),
        staged: linesOf(staged),
      },
      { files: expected, repeated: expected, commits: expected, staged: expected },
    );
    deepStrictEqual(commits.commits, ONE);
  });

/** @hime5 h56m.test.commits.range */
interface Range {
  readonly given: readonly string[];
  readonly expected: readonly string[];
}

/** @hime5 h56m.test.commits.ranges */
const RANGES: readonly Range[] = [
  { given: ["HEAD"], expected: ["one.ts", "three.ts", "two.ts"] },
  { given: ["HEAD~1"], expected: ["one.ts", "two.ts"] },
  { given: ["HEAD~1..HEAD"], expected: ["three.ts"] },
  { given: ["HEAD~2..HEAD~1"], expected: ["two.ts"] },
  { given: ["HEAD~1.."], expected: ["three.ts"] },
  { given: ["..HEAD~1"], expected: ["one.ts", "two.ts"] },
  { given: ["nowhere..HEAD"], expected: ["one.ts", "three.ts", "two.ts"] },
];

/** @hime5 h56m.test.commits.refusal */
interface Refusal {
  readonly given: readonly string[];
  readonly said: string;
}

/** @hime5 h56m.test.commits.refusals */
const REFUSALS: readonly Refusal[] = [
  { given: [""], said: "takes one range such as origin/main..HEAD" },
  { given: ["HEAD~2..HEAD..HEAD"], said: "takes one range such as origin/main..HEAD" },
  { given: ["HEAD~2...HEAD"], said: "write HEAD~2..HEAD" },
  { given: ["nowhere"], said: "unknown revision" },
];

/** @hime5 h56m.test.commits.three-commits */
const threeCommits = Effect.gen(function* threeCommits() {
  const root = yield* repository({ "one.ts": LEAK });
  yield* commitFiles(root, {});
  yield* commitFiles(root, { "two.ts": LEAK });
  yield* commitFiles(root, { "three.ts": LEAK });
  return root;
});

const filesOf = (outcome: Outcome): readonly string[] =>
  pipe(
    outcome.findings,
    Arr.map(({ file }) => file),
    Arr.sortBy(Str.Order),
  );

/** @hime5 h56m.test.commits.reads-ranges */
const readsRanges = Effect.gen(function* readsRanges() {
  const root = yield* threeCommits;
  const read = yield* Effect.forEach(
    RANGES,
    ({ given }) =>
      commitsCheck(contextOf(root, SETTINGS, given)).pipe(
        Effect.map((outcome) => ({
          given,
          expected: filesOf(outcome),
          commits: outcome.commits,
        })),
      ),
    { concurrency: 1 },
  );

  deepStrictEqual(
    read,
    pipe(
      RANGES,
      Arr.map(({ given, expected }) => ({ given, expected, commits: expected.length })),
    ),
  );
});

/** @hime5 h56m.test.commits.refuses-ranges */
const refusesRanges = Effect.gen(function* refusesRanges() {
  const root = yield* threeCommits;
  const said = yield* Effect.forEach(
    REFUSALS,
    ({ given }) => commitsCheck(contextOf(root, SETTINGS, given)).pipe(Effect.flip),
    { concurrency: 1 },
  );
  const wrong = pipe(
    Arr.zip(REFUSALS, said),
    Arr.filter(([refusal, { message }]) => !Str.includes(refusal.said)(message)),
    Arr.map(([{ given }, { message }]) => [given, message]),
  );

  deepStrictEqual(wrong, []);
});

/** @hime5 h56m.test.commits.reads-shallow-clones */
const readsShallowClones = Effect.gen(function* readsShallowClones() {
  const origin = yield* threeCommits;
  const root = yield* emptyDirectory;
  yield* gitIn(root, ["clone", "-q", "--depth=2", `file://${origin}`, "."]);
  const last = yield* commitsCheck(contextOf(root, SETTINGS, ["HEAD~1..HEAD"]));
  const refusal = yield* commitsCheck(contextOf(root, SETTINGS, ["HEAD~2..HEAD"])).pipe(
    Effect.flip,
  );

  deepStrictEqual([filesOf(last), last.commits], [["three.ts"], ONE]);
  assertTrue(Str.includes("git fetch --unshallow")(refusal.message), refusal.message);
});

/** @hime5 h56m.test.commits.config */
const CONFIG = `export default {
  h56m: {
    plugins: {
      local: { rules: { github: { meta: { description: "A token" }, regex: "ghp_[0-9a-zA-Z]{36}" } } },
    },
    rules: { "local/github": "error" },
  },
};
`;

/** @hime5 h56m.test.commits.bin */
const BIN = `${import.meta.dirname}/../bin/h56m.ts`;

const refusalOf = (
  root: string,
  args: readonly string[],
  env: Readonly<Record<string, string>>,
): Effect.Effect<string, string, FixtureServices> =>
  run("node", [BIN, ...args], { cwd: root, env }).pipe(
    Effect.flip,
    Effect.map(({ message }) => message),
  );

/** @hime5 h56m.test.commits.fetches-lacking-files */
const fetchesLackingFiles = Effect.gen(function* fetchesLackingFiles() {
  const origin = yield* threeCommits;
  yield* gitIn(origin, ["config", "uploadpack.allowFilter", "true"]);
  yield* gitIn(origin, ["config", "uploadpack.allowAnySHA1InWant", "true"]);
  const root = yield* emptyDirectory;
  yield* gitIn(root, ["clone", "-qn", "--filter=blob:none", `file://${origin}`, "."]);
  yield* writeFiles(root, { "vite.config.ts": CONFIG });
  const printed = yield* refusalOf(root, ["commits", "HEAD~1..HEAD"], {
    GIT_ALLOW_PROTOCOL: "file",
  });
  const named = pipe(
    ["one.ts", "two.ts", "three.ts", "1 コミット"],
    Arr.filter((part) => Str.includes(part)(printed)),
  );

  deepStrictEqual(named, ["three.ts", "1 コミット"]);
});

/** @hime5 h56m.test.commits.another-owner */
const ANOTHER_OWNER = {
  GIT_TEST_ASSUME_DIFFERENT_OWNER: "1",
  GIT_CONFIG_COUNT: "1",
  GIT_CONFIG_KEY_0: "safe.directory",
  GIT_CONFIG_VALUE_0: "",
};

/** @hime5 h56m.test.commits.repeats-what-git-says */
const repeatsWhatGitSays = Effect.gen(function* repeatsWhatGitSays() {
  const root = yield* threeCommits;
  yield* writeFiles(root, { "vite.config.ts": CONFIG });
  const files = yield* refusalOf(root, [], ANOTHER_OWNER);
  const commits = yield* refusalOf(root, ["commits", "HEAD~1..HEAD"], ANOTHER_OWNER);

  assertTrue(Str.includes("dubious ownership")(files), files);
  assertTrue(Str.includes("three.ts")(commits), commits);
});

/** @hime5 h56m.test.commits.lost */
interface Lost {
  readonly name: string;
  readonly revision: string;
}

/** @hime5 h56m.test.commits.lost-objects */
const LOST: readonly Lost[] = [
  { name: "a commit", revision: "HEAD~1" },
  { name: "a tree", revision: "HEAD^{tree}" },
  { name: "a file", revision: "HEAD:three.ts" },
];

const failsWithout = ({ revision }: Lost): Effect.Effect<void, Outcome, FixtureServices> =>
  Effect.gen(function* fails() {
    const fs = yield* FileSystem.FileSystem;
    const path = yield* Path.Path;
    const root = yield* threeCommits;
    const id = yield* gitIn(root, ["rev-parse", revision]);
    const [directory, name] = [Str.takeLeft(TWO)(id), Str.slice(TWO)(id)];
    yield* fs.remove(path.join(root, ".git/objects", directory, name)).pipe(Effect.orDie);
    const failure = yield* commitsCheck(contextOf(root, SETTINGS, ["HEAD~2..HEAD"])).pipe(
      Effect.flip,
    );

    assertTrue(Str.includes(id)(failure.message), failure.message);
  });

/** @hime5 h56m.test.commits.fails-on-a-broken-branch */
const failsOnABrokenBranch = Effect.gen(function* failsOnABrokenBranch() {
  const root = yield* threeCommits;
  yield* writeFiles(root, { ".git/refs/heads/main": "broken\n" });
  const range = yield* commitsCheck(contextOf(root, SETTINGS, ["HEAD~1..HEAD"])).pipe(Effect.flip);
  const all = yield* commitsCheck(contextOf(root, SETTINGS, ["HEAD"])).pipe(Effect.flip);
  const staged = yield* stagedCheck(contextOf(root, SETTINGS)).pipe(Effect.flip);
  const silent = pipe(
    [range, all, staged],
    Arr.filter(({ message }) => !Str.includes("could not be decoded")(message)),
  );

  deepStrictEqual(silent, []);
});

/** @hime5 h56m.test.commits.marker-settings */
const MARKER_SETTINGS: H56mSettings = {
  plugins: { marker: nativePlugin(NATIVE) },
  rules: { "marker/no-marker": "error" },
};

/** @hime5 h56m.test.commits.message */
interface Message {
  readonly name: string;
  readonly message: string;
  readonly settings: H56mSettings;
  readonly expected: readonly string[];
}

/** @hime5 h56m.test.commits.off-everywhere */
const OFF_EVERYWHERE = {
  ignores: ["**"],
  overrides: [{ files: ["**"], rules: { "local/github": "off" } }],
} satisfies H56mSettings;

/** @hime5 h56m.test.commits.any-file */
const anyFile = defineRule({ meta: { description: "Any file" }, path: ".*" });

/** @hime5 h56m.test.commits.messages */
const MESSAGES: readonly Message[] = [
  {
    name: "a secret in the subject",
    message: `add ${TOKEN}`,
    settings: SETTINGS,
    expected: ["1:5 local/github"],
  },
  {
    name: "a secret in the body",
    message: `a commit\n\ncurl で ${TOKEN} を送った`,
    settings: SETTINGS,
    expected: ["3:8 local/github"],
  },
  {
    name: "a secret in a trailer",
    message: `a commit\n\na body\n\nToken: ${TOKEN}`,
    settings: SETTINGS,
    expected: ["5:8 local/github"],
  },
  {
    name: "a rule written in Rust",
    message: `a commit\n\n${MARKER}`,
    settings: MARKER_SETTINGS,
    expected: ["3:1 marker/no-marker"],
  },
  {
    name: "ignores for every file",
    message: TOKEN,
    settings: { ...SETTINGS, ignores: OFF_EVERYWHERE.ignores },
    expected: ["1:1 local/github"],
  },
  {
    name: "overrides for every file",
    message: TOKEN,
    settings: { ...SETTINGS, overrides: OFF_EVERYWHERE.overrides },
    expected: ["1:1 local/github"],
  },
  {
    name: "ignores and overrides of a preset",
    message: TOKEN,
    settings: { ...SETTINGS, extends: [OFF_EVERYWHERE] },
    expected: ["1:1 local/github"],
  },
  {
    name: "a rule that only an override turns on",
    message: TOKEN,
    settings: {
      plugins: { local },
      overrides: [{ files: ["**"], rules: { "local/github": "error" } }],
    },
    expected: [],
  },
  {
    name: "a rule that finds a file by its name",
    message: TOKEN,
    settings: {
      plugins: { local: definePlugin({ rules: { "any-file": anyFile } }) },
      rules: { "local/any-file": "error" },
    },
    expected: [],
  },
  {
    name: "an ignored secret",
    message: KNOWN,
    settings: { ...SETTINGS, ignoredSecrets: [KNOWN_DIGEST] },
    expected: [],
  },
  {
    name: "a filter that sees an empty path",
    message: TOKEN,
    settings: { ...SETTINGS, filter: 'attributes["path"] == ""' },
    expected: [],
  },
];

const placeOf = (commit: string): string => `コミット ${Str.takeLeft(TWELVE)(commit)} の文`;

const commitSaying = (
  root: string,
  message: string,
): Effect.Effect<string, never, FixtureServices> =>
  Effect.gen(function* commit() {
    yield* gitIn(root, ["commit", "-q", "--allow-empty", "-m", message]);
    return yield* gitIn(root, ["rev-parse", "HEAD"]);
  });

const readsMessage = ({
  message,
  settings,
  expected,
}: Message): Effect.Effect<void, ToolError, FixtureServices> =>
  Effect.gen(function* reads() {
    const root = yield* repository({ "kept.ts": "export {};\n" });
    const commit = yield* commitSaying(root, message);
    const outcome = yield* commitsCheck(contextOf(root, settings, ["HEAD"]));
    const found = pipe(
      outcome.findings,
      Arr.map(({ file, line, column, rule }) => {
        const place = pipe([file, line, column], Arr.filter(Predicate.isNotUndefined));
        return `${pipe(place, Arr.map(String), Arr.join(":"))} ${rule}`;
      }),
    );

    deepStrictEqual(
      found,
      pipe(
        expected,
        Arr.map((place) => `${placeOf(commit)}:${place}`),
      ),
    );
    deepStrictEqual(outcome.commits, ONE);
  });

/** @hime5 h56m.test.commits.merged-topic */
const mergedTopic = Effect.gen(function* mergedTopic() {
  const root = yield* repository({ "vite.config.ts": CONFIG });
  const base = yield* commitSaying(root, `old ${TOKEN}`);
  yield* gitIn(root, ["checkout", "-q", "-b", "topic"]);
  const topic = yield* commitSaying(root, `topic ${TOKEN}`);
  yield* gitIn(root, ["checkout", "-q", "main"]);
  yield* gitIn(root, ["merge", "-q", "--no-ff", "-m", `merge ${TOKEN}`, "topic"]);
  const merge = yield* gitIn(root, ["rev-parse", "HEAD"]);
  return { root, base, topic, merge };
});

/** @hime5 h56m.test.commits.reads-messages-of-the-range */
const readsMessagesOfTheRange = Effect.gen(function* readsMessagesOfTheRange() {
  const { root, base, topic, merge } = yield* mergedTopic;
  const outcome = yield* commitsCheck(contextOf(root, SETTINGS, [`${base}..HEAD`]));

  deepStrictEqual(filesOf(outcome), Arr.sort([placeOf(topic), placeOf(merge)], Str.Order));
  deepStrictEqual(outcome.commits, TWO);
});

/** @hime5 h56m.test.commits.prints-the-commit */
const printsTheCommit = Effect.gen(function* printsTheCommit() {
  const { root, topic, merge } = yield* mergedTopic;
  const printed = yield* refusalOf(root, ["commits", `${topic}..HEAD`], {});

  assertTrue(Str.includes(`[${placeOf(merge)}:1:7]`)(printed), printed);
  assertTrue(Str.includes("1 コミットを 1 個のルールで")(printed), printed);
});

/** @hime5 h56m.test.commits.three-markers */
const markedCommits = Effect.gen(function* markedCommits() {
  const old = `// ${MARKER}\n`;
  const root = yield* repository({ "src/marker.ts": old });
  yield* commitFiles(root, {});
  yield* commitFiles(root, { "src/marker.ts": `${old}export const x = 1;\n${old}` });
  yield* commitFiles(root, { "src/marker.ts": `${old}export const x = 2;\n${old}` });
  return root;
});

/** @hime5 h56m.test.commits.reports-changed-lines */
const reportsChangedLines = Effect.gen(function* reportsChangedLines() {
  const root = yield* markedCommits;
  const both = yield* commitsCheck(contextOf(root, MARKER_SETTINGS, ["HEAD~2..HEAD"]));
  const last = yield* commitsCheck(contextOf(root, MARKER_SETTINGS, ["HEAD~1..HEAD"]));
  yield* gitIn(root, ["reset", "-q", "--soft", "HEAD~2"]);
  const staged = yield* stagedCheck(contextOf(root, MARKER_SETTINGS));

  deepStrictEqual(linesOf(both), ["src/marker.ts:3 marker/no-marker"]);
  deepStrictEqual(linesOf(last), []);
  deepStrictEqual(linesOf(staged), ["src/marker.ts:3 marker/no-marker"]);
});

/** @hime5 h56m.test.commits.reads-only-staged */
const readsOnlyStaged = Effect.gen(function* readsOnlyStaged() {
  const root = yield* repository({ "old.ts": LEAK });
  yield* commitFiles(root, {});
  yield* writeFiles(root, { "staged.ts": LEAK, "loose.ts": LEAK });
  yield* gitIn(root, ["add", "staged.ts"]);
  const outcome = yield* stagedCheck(contextOf(root, SETTINGS));

  deepStrictEqual(filesOf(outcome), ["staged.ts"]);
});

/** @hime5 h56m.test.commits.reads-sparse-folders */
const readsSparseFolders = Effect.gen(function* readsSparseFolders() {
  const root = yield* repository({ "in/a.ts": "a\n", "out/old.ts": LEAK, "out/b.ts": "b\n" });
  yield* commitFiles(root, {});
  yield* commitFiles(root, { "out/b.ts": LEAK });
  yield* gitIn(root, ["sparse-checkout", "set", "--cone", "--sparse-index", "in"]);
  yield* gitIn(root, ["reset", "-q", "--soft", "HEAD~1"]);
  const entries = yield* gitIn(root, ["ls-files", "--sparse"]);
  const outcome = yield* stagedCheck(contextOf(root, SETTINGS));

  assertTrue(Str.includes("out/\n")(`${entries}\n`), entries);
  deepStrictEqual(linesOf(outcome), ["out/b.ts:1 local/github"]);
});

layer(nodeServicesLayer)("h56m commits and h56m staged", (it) => {
  it.effect.each(CASES)("agree with h56m on $name", (given) => agrees(given).pipe(Effect.scoped));

  it.effect("read a range", () => readsRanges.pipe(Effect.scoped));

  it.effect("refuse what is not one range", () => refusesRanges.pipe(Effect.scoped));

  it.effect("read the commits of a shallow clone that have their parents", () =>
    readsShallowClones.pipe(Effect.scoped),
  );

  it.effect("fetch the files that a partial clone lacks", () =>
    fetchesLackingFiles.pipe(Effect.scoped),
  );

  it.effect("repeat what Git says when it does not read the repository", () =>
    repeatsWhatGitSays.pipe(Effect.scoped),
  );

  it.effect.each(LOST)("fail when the range lacks $name", (given) =>
    failsWithout(given).pipe(Effect.scoped),
  );

  it.effect("fail when the branch cannot be read", () => failsOnABrokenBranch.pipe(Effect.scoped));

  it.effect("report only the changed lines that a rule written in Rust names", () =>
    reportsChangedLines.pipe(Effect.scoped),
  );
});

layer(nodeServicesLayer)("h56m staged", (it) => {
  it.effect("reads the index alone", () => readsOnlyStaged.pipe(Effect.scoped));

  it.effect("reads the folders that a sparse checkout leaves out", () =>
    readsSparseFolders.pipe(Effect.scoped),
  );
});

layer(nodeServicesLayer)("h56m commits on the messages of the commits", (it) => {
  it.effect.each(MESSAGES)("with $name", (given) => readsMessage(given).pipe(Effect.scoped));

  it.effect("reads every commit of the range, merges too", () =>
    readsMessagesOfTheRange.pipe(Effect.scoped),
  );

  it.effect("prints the commit", () => printsTheCommit.pipe(Effect.scoped));
});
