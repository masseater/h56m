import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import { deepStrictEqual } from "@effect/vitest/utils";
import { run } from "@r_masseater/node-repo/process";
import { selects } from "@r_masseater/quinvaro/glob";
import type { mergeOutcomes, installAll } from "@r_masseater/vpa";
import {
  Array as Arr,
  Boolean as Bool,
  Context,
  Effect,
  FileSystem,
  Layer,
  Option,
  Path,
  Record as Rec,
  Schema,
  String as Str,
  pipe,
} from "effect";

import { commitsCheck, stagedCheck } from "./commits.ts";
import { linter } from "./linter.ts";
import { IDENTITY, TOKEN } from "./repository.test.fixture.ts";
import type { Files, FixtureServices } from "./repository.test.fixture.ts";

const { definePlugin, defineRule, nativePlugin } = linter;

type H56mSettings = (typeof linter)["settings"]["Type"];

type Outcome = ReturnType<typeof mergeOutcomes>;

type ToolError = Effect.Error<typeof installAll>;

/** @hime5 h56m.test.settings.timeout */
const TIMEOUT = 600_000;

/** @hime5 h56m.test.settings.runs */
const RUNS = 25;

/** @hime5 h56m.test.settings.seed */
const SEED = 1;

/** @hime5 h56m.test.settings.first-line */
const FIRST_LINE = 1;

/** @hime5 h56m.test.settings.most */
const MOST = 2;

/** @hime5 h56m.test.settings.native-plugin */
const NATIVE = new URL("../test-plugin/Cargo.toml", import.meta.url).href;

/** @hime5 h56m.test.settings.paths */
const PATHS = ["docs/d.md", "fixtures/c.ts", "src/a.ts", "src/b.test.ts"];

/** @hime5 h56m.test.settings.github-digest */
const GITHUB_DIGEST = "87eade6498cc0be3207bf8dbb25e298cf66c568e42fc08e699c36d32faf58791";

/** @hime5 h56m.test.settings.other-token */
const OTHER = Arr.join(["abc", "7Hk5Pd0Ja8Qe2T4Fq8sLm2Zt9Wn6Rb1Yc3Xv"], "_");

/** @hime5 h56m.test.settings.other-digest */
const OTHER_DIGEST = "1d85d17bcb361991cf1aa169d8cacf330e16bf0e8e939c4af5996e2f359512d2";

/** @hime5 h56m.test.settings.marker */
const MARKER = Arr.join(["h56m-test", "secret-x"], "-");

/** @hime5 h56m.test.settings.text */
const TEXT = Arr.join(
  [TOKEN, OTHER, "pair-1234", "piece-5678", MARKER, "", "", "piece-9012", ""],
  "\n",
);

/** @hime5 h56m.test.settings.by-path */
const BY_PATH = 'attributes["path"] startsWith "fixtures/"';

/** @hime5 h56m.test.settings.by-secret */
const BY_SECRET = 'finding["secret"] startsWith "ghp_"';

/** @hime5 h56m.test.settings.github */
const github = defineRule({
  meta: { description: "A GitHub personal access token" },
  regex: "ghp_[0-9a-zA-Z]{36}",
  keywords: ["ghp_"],
  specificity: 2,
});

/** @hime5 h56m.test.settings.piece */
const piece = defineRule({ meta: { description: "A piece" }, regex: "piece-[0-9]{4}" });

/** @hime5 h56m.test.settings.one */
const one = definePlugin({
  rules: {
    any: { meta: { description: "Any token" }, regex: "[a-z]{3}_[0-9a-zA-Z]{36}" },
    github,
    outside: {
      meta: { description: "A token outside fixtures" },
      regex: "abc_[0-9a-zA-Z]{36}",
      prefilter: BY_PATH,
    },
    pair: {
      meta: { description: "A pair" },
      regex: "pair-[0-9]{4}",
      components: [{ rule: piece, within: "2L" }],
    },
    piece,
  },
});

/** @hime5 h56m.test.settings.two */
const two = definePlugin({ rules: { github, piece } });

/** @hime5 h56m.test.settings.entry-schema */
const EntrySchema = Schema.Literals(["error", "off", "unset"]);

/** @hime5 h56m.test.settings.rules-schema */
const RulesSchema = Schema.Struct({
  "one/any": EntrySchema,
  "one/github": EntrySchema,
  "one/outside": EntrySchema,
  "one/pair": EntrySchema,
  "one/piece": EntrySchema,
  "two/github": EntrySchema,
  "two/piece": EntrySchema,
  "rust/no-marker": EntrySchema,
});

type Entry = typeof EntrySchema.Type;

/** @hime5 h56m.test.settings.few */
const few = Schema.isMaxLength(MOST);

/** @hime5 h56m.test.settings.files-schema */
const FilesSchema = Schema.Literals(["docs/**", "fixtures/**", "**/*.test.ts", "src/**"]).pipe(
  Schema.Array,
  Schema.check(few),
);

/** @hime5 h56m.test.settings.layer-schema */
const LayerSchema = Schema.Struct({
  rules: RulesSchema,
  overrides: Schema.Struct({ files: FilesSchema, rules: RulesSchema }).pipe(
    Schema.Array,
    Schema.check(few),
  ),
  ignores: FilesSchema,
  filter: Schema.Literals(["", BY_PATH, BY_SECRET]),
  ignoredSecret: Schema.Literals(["", GITHUB_DIGEST, OTHER_DIGEST]),
});

type Written = typeof LayerSchema.Type;

/** @hime5 h56m.test.settings.layers-schema */
const LayersSchema = Schema.Struct({
  presets: LayerSchema.pipe(Schema.Array, Schema.check(few)),
  own: LayerSchema,
});

type Layers = typeof LayersSchema.Type;

const isSet = (entry: Entry): entry is Exclude<Entry, "unset"> => entry !== "unset";

const written = (given: Written): H56mSettings => ({
  rules: pipe(given.rules, Rec.filter(isSet)),
  overrides: pipe(
    given.overrides,
    Arr.map(({ files, rules }) => ({ files, rules: pipe(rules, Rec.filter(isSet)) })),
  ),
  ignores: given.ignores,
  ...pipe({ filter: given.filter }, Rec.filter(Str.isNonEmpty)),
  ...pipe(
    { ignoredSecrets: pipe([given.ignoredSecret], Arr.filter(Str.isNonEmpty)) },
    Rec.filter(Arr.isReadonlyArrayNonEmpty),
  ),
});

const settingsOf = ({ presets, own }: Layers): H56mSettings => ({
  plugins: { one, two, rust: nativePlugin(NATIVE) },
  extends: pipe([...presets, own], Arr.map(written)),
});

const activeAt = (layers: readonly Written[], path: string): ReadonlySet<string> => {
  const overridden = pipe(
    layers,
    Arr.flatMap(({ overrides }) => overrides),
    Arr.filter(({ files }) => selects(files)(path)),
  );
  const entries = pipe(
    [...layers, ...overridden],
    Arr.map(({ rules }) => pipe(rules, Rec.filter(isSet))),
    Arr.flatMap(Rec.toEntries),
    Rec.fromEntries,
  );
  return new Set(
    pipe(
      entries,
      Rec.filter((entry) => entry === "error"),
      Rec.keys,
    ),
  );
};

const lastOf = (values: readonly string[]): string =>
  pipe(
    values,
    Arr.filter(Str.isNonEmpty),
    Arr.last,
    Option.getOrElse(() => ""),
  );

const tokenRules = (active: ReadonlySet<string>): readonly string[] => {
  if (active.has("one/github") || active.has("two/github")) {
    return ["one/github", "two/github"];
  }
  return ["one/any"];
};

const when = (holds: boolean, rules: readonly string[]): readonly string[] =>
  pipe(
    rules,
    Arr.filter(() => holds),
  );

const expectedAt =
  (layers: readonly Written[]) =>
  (path: string): readonly string[] => {
    const active = activeAt(layers, path);
    const filter = lastOf(
      pipe(
        layers,
        Arr.map((given) => given.filter),
      ),
    );
    const ignored = lastOf(
      pipe(
        layers,
        Arr.map(({ ignoredSecret }) => ignoredSecret),
      ),
    );
    const isFixture = Str.startsWith("fixtures/")(path);
    const isKept = filter !== BY_PATH || !isFixture;
    const byLine = [
      when(isKept && filter !== BY_SECRET && ignored !== GITHUB_DIGEST, tokenRules(active)),
      when(isKept && ignored !== OTHER_DIGEST, ["one/any", ...when(!isFixture, ["one/outside"])]),
      when(isKept, ["one/pair"]),
      when(isKept && !active.has("one/pair"), ["one/piece", "two/piece"]),
      ["rust/no-marker"],
      [],
      [],
      when(isKept, ["one/piece", "two/piece"]),
    ];
    return pipe(
      byLine,
      Arr.flatMap((rules, index) =>
        pipe(
          rules,
          Arr.filter((rule) => active.has(rule)),
          Arr.map((rule) => `${path}:${String(index + FIRST_LINE)} ${rule}`),
        ),
      ),
    );
  };

const expectedOf = ({ presets, own }: Layers): readonly string[] => {
  const layers = [...presets, own];
  const ignores = pipe(
    layers,
    Arr.flatMap((given) => given.ignores),
  );
  const expected = pipe(
    PATHS,
    Arr.filter((path) => !selects(ignores)(path)),
    Arr.flatMap(expectedAt(layers)),
  );
  return Arr.sort(expected, Str.Order);
};

const linesOf = ({ findings }: Outcome): readonly string[] => {
  const lines = pipe(
    findings,
    Arr.map(({ file, line, rule }) => `${file}:${String(line)} ${rule}`),
  );
  return Arr.sort(lines, Str.Order);
};

/** @hime5 h56m.test.settings.idle */
const IDLE = "効いていない設定がある";

const answerOf = <Services>(
  check: Effect.Effect<Outcome, ToolError, Services>,
): Effect.Effect<readonly string[], never, Services> =>
  check.pipe(Effect.match({ onFailure: ({ message }) => [message], onSuccess: linesOf }));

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

const commitFiles = (root: string, files: Files): Effect.Effect<string, never, FixtureServices> =>
  Effect.gen(function* commit() {
    yield* writeFiles(root, files);
    yield* gitIn(root, ["add", "-A"]);
    yield* gitIn(root, ["commit", "-q", "--allow-empty", "-m", "a commit"]);
    return yield* gitIn(root, ["rev-parse", "HEAD"]);
  });

class Fixture extends Context.Service<Fixture, { readonly root: string; readonly range: string }>()(
  "@r_masseater/h56m/settings.boundary.test/Fixture",
) {}

/** @hime5 h56m.test.settings.fixture-layer */
const fixtureLayer = Layer.effect(
  Fixture,
  Effect.gen(function* fixture() {
    const fs = yield* FileSystem.FileSystem;
    const root = yield* fs.makeTempDirectoryScoped({ prefix: "h56m-test-" }).pipe(Effect.orDie);
    yield* gitIn(root, ["init", "-q", "-b", "main"]);
    yield* writeFiles(root, { ".gitignore": "node_modules\n" });
    const base = yield* commitFiles(root, {});
    const files = pipe(
      PATHS,
      Arr.map((path): readonly [string, string] => [path, TEXT]),
      Rec.fromEntries,
    );
    const head = yield* commitFiles(root, files);
    yield* gitIn(root, ["tag", "added", head]);
    yield* gitIn(root, ["reset", "-q", "--soft", base]);
    return { root, range: `${base}..added` };
  }),
).pipe(Layer.provideMerge(nodeServicesLayer));

const agrees = (given: Layers): Effect.Effect<void, ToolError, Fixture | FixtureServices> =>
  Effect.gen(function* agree() {
    const { root, range } = yield* Fixture;
    const context = { key: "h56m", root, configFiles: [], settings: settingsOf(given) };
    const files = yield* answerOf(linter.check({ ...context, arguments: [] }));
    const again = yield* answerOf(linter.check({ ...context, arguments: [] }));
    const commits = yield* answerOf(commitsCheck({ ...context, arguments: [range] }));
    const staged = yield* answerOf(stagedCheck({ ...context, arguments: [] }));
    const isRefused = pipe(files, Arr.some(Str.startsWith(IDLE)));
    const expected = Bool.match(isRefused, {
      onFalse: () => expectedOf(given),
      onTrue: () => files,
    });

    deepStrictEqual(
      { files, again, commits, staged },
      { files: expected, again: expected, commits: expected, staged: expected },
    );
  });

layer(fixtureLayer)("h56m, h56m commits and h56m staged", (it) => {
  it.effect.prop(
    "report the same secrets under any settings",
    { layers: LayersSchema },
    ({ layers }) => agrees(layers),
    { timeout: TIMEOUT, arbitrary: { runs: RUNS, seed: SEED } },
  );
});
