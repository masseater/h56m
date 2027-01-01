import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import { assertTrue, deepStrictEqual } from "@effect/vitest/utils";
import { run } from "@r_masseater/node-repo/process";
import { lintFiles, testRepository } from "@r_masseater/vpa-lintframe/testing";
import { checkTool } from "@r_masseater/vpa/run";
import {
  Array as Arr,
  Effect,
  FileSystem,
  Option,
  Path,
  String as Str,
  Struct,
  pipe,
} from "effect";

import { definePlugin, defineRule, h56m, nativePlugin } from "./index.ts";
import { IDENTITY, LEAK, TOKEN } from "./repository.test.fixture.ts";
import type { H56mSettings } from "./settings.ts";

type Findings = Effect.Success<ReturnType<typeof lintFiles>>;

/** @hime5 h56m.test.linter.native-plugin */
const NATIVE = new URL("../test-plugin/Cargo.toml", import.meta.url).href;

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

const filesOf = (findings: Findings): readonly string[] =>
  pipe(
    findings,
    Arr.map(({ file }) => file),
    Arr.sortBy(Str.Order),
  );

/** @hime5 h56m.test.linter.reports-secrets */
const reportsSecrets = Effect.gen(function* reportsSecrets() {
  const findings = yield* lintFiles(h56m(), { files: FILES, settings: SETTINGS });

  deepStrictEqual(filesOf(findings), ["fixtures/b.ts", "src/a.ts"]);
  deepStrictEqual(
    pipe(
      findings,
      Arr.map(({ rule }) => rule),
      Arr.dedupe,
    ),
    ["local/github-pat"],
  );
});

/** @hime5 h56m.test.linter.placed */
const PLACED = {
  "a.json": `{"a":"${TOKEN}","b":"${TOKEN}"}\n`,
  "b.md": `値は「${TOKEN}」と 🔑 ${TOKEN} です。\n`,
  "c.pem": "BEGIN KEY\nabc\nEND KEY\n",
};

/** @hime5 h56m.test.linter.hidden */
const HIDDEN = Str.repeat(TOKEN.length)("*");

/** @hime5 h56m.test.linter.marks-the-found-value */
const marksTheFoundValue = Effect.gen(function* marksTheFoundValue() {
  const key = defineRule({ meta: { description: "A key" }, regex: "(?s)BEGIN KEY.*?END KEY" });
  const findings = yield* lintFiles(h56m(), {
    files: PLACED,
    settings: {
      plugins: { local: definePlugin({ rules: { "github-pat": github, key } }) },
      rules: { "local/github-pat": "error", "local/key": "error" },
    },
  });

  const marked = pipe(findings, Arr.map(Struct.pick(["file", "column", "length", "excerpt"])));

  deepStrictEqual(marked, [
    { file: "a.json", column: 7, length: 40, excerpt: `{"a":"${HIDDEN}","b":"${HIDDEN}"}` },
    { file: "a.json", column: 54, length: 40, excerpt: `{"a":"${HIDDEN}","b":"${HIDDEN}"}` },
    { file: "b.md", column: 4, length: 40, excerpt: `値は「${HIDDEN}」と 🔑 ${HIDDEN} です。` },
    { file: "b.md", column: 50, length: 40, excerpt: `値は「${HIDDEN}」と 🔑 ${HIDDEN} です。` },
    { file: "c.pem", column: 1, excerpt: Str.repeat("BEGIN KEY".length)("*") },
  ]);
});

/** @hime5 h56m.test.linter.folds-overrides-and-ignores */
const foldsOverridesAndIgnores = Effect.gen(function* foldsOverridesAndIgnores() {
  const { lint } = yield* testRepository(h56m(), FILES);
  const overridden = yield* lint({
    ...SETTINGS,
    overrides: [{ files: ["fixtures/**"], rules: { "local/github-pat": "off" } }],
  });
  const ignored = yield* lint({ ...SETTINGS, ignores: ["src/**"] });

  deepStrictEqual(filesOf(overridden), ["src/a.ts"]);
  deepStrictEqual(filesOf(ignored), ["fixtures/b.ts"]);
});

/** @hime5 h56m.test.linter.links */
const LINKS: readonly (readonly [string, string])[] = [
  ["fixtures", "linked"],
  ["src/a.ts", "linked.ts"],
  ["src/marker.ts", "linked-marker.ts"],
  ["nowhere", "broken"],
];

/** @hime5 h56m.test.linter.skips-links-and-removed-files */
const skipsLinksAndRemovedFiles = Effect.gen(function* skipsLinksAndRemovedFiles() {
  const fs = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const { root, lint } = yield* testRepository(h56m(), { ...FILES, "removed.ts": LEAK });
  yield* Effect.forEach(LINKS, ([to, from]) => fs.symlink(to, path.join(root, from)), {
    concurrency: 1,
    discard: true,
  });
  yield* run("git", [...IDENTITY, "add", "-A"], { cwd: root });
  yield* fs.remove(path.join(root, "removed.ts"));
  const findings = yield* lint({
    plugins: { local, marker: nativePlugin(NATIVE) },
    rules: { "local/github-pat": "error", "marker/no-marker": "error" },
  });

  deepStrictEqual(filesOf(findings), ["fixtures/b.ts", "src/a.ts", "src/marker.ts"]);
});

const digestOf = (findings: Findings): string =>
  pipe(
    Arr.head(findings),
    Option.map(({ message }) => message),
    Option.flatMap((message) => Arr.last(Str.split(message, "sha256:"))),
    Option.getOrElse(() => ""),
  );

/** @hime5 h56m.test.linter.filters-and-ignores-digests */
const filtersAndIgnoresDigests = Effect.gen(function* filtersAndIgnoresDigests() {
  const { lint } = yield* testRepository(h56m(), FILES);
  const filtered = yield* lint({
    ...SETTINGS,
    filter: 'matchesAny(attributes["path"], [`^fixtures/`])',
  });
  const first = yield* lint(SETTINGS);
  const known = yield* lint({ ...SETTINGS, ignoredSecrets: [digestOf(first)] });

  deepStrictEqual(filesOf(filtered), ["src/a.ts"]);
  deepStrictEqual(known, []);
});

/** @hime5 h56m.test.linter.refuses-rules-it-does-not-know */
const refusesUnknownRules = Effect.gen(function* refusesUnknownRules() {
  const { lint } = yield* testRepository(h56m(), FILES);
  const error = yield* lint({ ...SETTINGS, rules: { "local/none": "error" } }).pipe(Effect.flip);

  assertTrue(Str.includes("local/none")(error.message));
});

/** @hime5 h56m.test.linter.unreadable */
const UNREADABLE = [
  {
    broken: {
      ...github,
      components: [{ rule: github }, { rule: { meta: { description: "A part" }, regex: "(" } }],
    },
    said: 'local/broken component 2: invalid regex "("',
  },
  {
    broken: { ...github, components: [{ rule: github, within: "5 lines" }] },
    said: 'local/broken: within "5 lines" is not a distance, write digits and L for lines',
  },
  {
    broken: { ...github, valueGroup: 3 },
    said: "local/broken: valueGroup 3 is not a capture group of the regex, write a number up to 0",
  },
];

/** @hime5 h56m.test.linter.refuses-rules-it-cannot-read */
const refusesUnreadableRules = Effect.gen(function* refusesUnreadableRules() {
  const { lint } = yield* testRepository(h56m(), FILES);
  const refusals = yield* Effect.forEach(
    UNREADABLE,
    ({ broken, said }) =>
      lint({
        plugins: { local: definePlugin({ rules: { broken } }) },
        rules: { "local/broken": "error" },
      }).pipe(
        Effect.flip,
        Effect.map(({ message }) => ({ message, said })),
      ),
    { concurrency: 1 },
  );
  const wrong = pipe(
    refusals,
    Arr.filter(({ message, said }) => !Str.includes(said)(message)),
  );

  deepStrictEqual(wrong, []);
});

/** @hime5 h56m.test.linter.fails-without-rules */
const failsWithoutRules = Effect.gen(function* failsWithoutRules() {
  const { root } = yield* testRepository(h56m(), {
    ...FILES,
    "vite.config.ts": "export default { h56m: {} };\n",
  });
  const error = yield* checkTool(h56m(), root).pipe(Effect.flip);

  assertTrue(Str.includes("有効なルールが 0 個")(error.message), error.message);
});

/** @hime5 h56m.test.linter.runs-rust-rules */
const runsRustRules = Effect.gen(function* runsRustRules() {
  const { lint } = yield* testRepository(h56m(), FILES);
  const findings = yield* lint({
    plugins: { local, marker: nativePlugin(NATIVE) },
    rules: { "local/github-pat": "error", "marker/no-marker": "error" },
  });

  deepStrictEqual(
    pipe(
      findings,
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

layer(nodeServicesLayer)("h56m linter", (it) => {
  it.effect("reports a secret under the id of the rule", () => reportsSecrets.pipe(Effect.scoped));

  it.effect("reads each tracked file once and skips links and removed files", () =>
    skipsLinksAndRemovedFiles.pipe(Effect.scoped),
  );

  it.effect("marks a found value from its start to its end", () =>
    marksTheFoundValue.pipe(Effect.scoped),
  );

  it.effect("folds overrides and ignores", () => foldsOverridesAndIgnores.pipe(Effect.scoped));

  it.effect("filters findings and ignores known digests", () =>
    filtersAndIgnoresDigests.pipe(Effect.scoped),
  );

  it.effect("runs a rule written in Rust next to the data rules", () =>
    runsRustRules.pipe(Effect.scoped),
  );
});

layer(nodeServicesLayer)("h56m linter, wrong settings", (it) => {
  it.effect("refuses a rule id no plugin has", () => refusesUnknownRules.pipe(Effect.scoped));

  it.effect("refuses a rule it cannot read, with the id of the rule", () =>
    refusesUnreadableRules.pipe(Effect.scoped),
  );

  it.effect("fails when no rule is enabled", () => failsWithoutRules.pipe(Effect.scoped));
});
