import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import { resolve } from "@r_masseater/h56m";
import type { defineRule, h56m } from "@r_masseater/h56m";
import { chosenIn, makeDetector } from "@r_masseater/h56m/detector";
import {
  Array as Arr,
  Boolean as Bool,
  Config,
  Effect,
  FileSystem,
  Option,
  Path,
  Predicate,
  Record as Rec,
  Schema,
  String as Str,
  pipe,
} from "effect";
import type { PlatformError, Scope } from "effect";
import { ChildProcess, ChildProcessSpawner } from "effect/process";
import { expect } from "vite-plus/test";

import { betterleaks } from "#/betterleaks.ts";
import { recommended } from "#/index.ts";

import {
  CONFIGURE_SECRET_RULES_SOLUTIONS,
  SCAN_FOR_SECRETS_SOLUTIONS,
} from "./skill-tasks.test.fixture.ts";

type Chosen = ReturnType<typeof chosenIn>[number];

type Finding = Effect.Success<
  ReturnType<Effect.Success<ReturnType<typeof makeDetector>>["scanGit"]>
>[number];

type GitSource = Parameters<
  Effect.Success<ReturnType<typeof makeDetector>>["scanGit"]
>[0]["source"];

type H56mError = Effect.Error<ReturnType<typeof makeDetector>>;

type H56mRule = Parameters<typeof defineRule>[0];

type H56mSettings = ReturnType<typeof h56m>["settings"]["Type"];

const taggedError = Schema.TaggedError;

class GradeError extends taggedError<GradeError, { readonly brand: unique symbol }>()(
  "GradeError",
  { message: Schema.String },
) {}

/** @hime5 h56m-rules.test.skill-tasks.token */
const TOKEN = Arr.join(["ghp", "4Fq8sLm2Zt9Wn6Rb1Yc3Xv7Hk5Pd0Ja8Qe2T"], "_");

/** @hime5 h56m-rules.test.skill-tasks.leak */
const LEAK = `export const token = "${TOKEN}";\n`;

/** @hime5 h56m-rules.test.skill-tasks.clean */
const CLEAN = "export const answer = 42;\n";

/** @hime5 h56m-rules.test.skill-tasks.aws */
const AWS = `aws_access_key_id = ${Arr.join(["AKIA", "Z7XQ2JN4VBD3KPLM"], "")}\n`;

/** @hime5 h56m-rules.test.skill-tasks.acme */
const ACME = `const acme = "${Arr.join(["acme_live", "Ab3dEf6hIj9kLm2nOp5qRs8t"], "_")}";\n`;

/** @hime5 h56m-rules.test.skill-tasks.pushed */
const PUSHED = "new.ts betterleaks/github-pat";

/** @hime5 h56m-rules.test.skill-tasks.identity */
const IDENTITY = [
  "-c",
  "user.name=h56m",
  "-c",
  "user.email=h56m@example.invalid",
  "-c",
  "commit.gpgsign=false",
];

/** @hime5 h56m-rules.test.skill-tasks.timeout */
const TIMEOUT = 120_000;

/** @hime5 h56m-rules.test.skill-tasks.sequential */
const SEQUENTIAL = { concurrency: 1, discard: true } as const;

/** @hime5 h56m-rules.test.skill-tasks.services */
type Services = ChildProcessSpawner.ChildProcessSpawner | FileSystem.FileSystem | Path.Path;

/** @hime5 h56m-rules.test.skill-tasks.scanner */
type Scanner = (root: string) => Effect.Effect<readonly Finding[], H56mError>;

/** @hime5 h56m-rules.test.skill-tasks.sample */
interface Sample {
  readonly path: string;
  readonly text: string;
}

/** @hime5 h56m-rules.test.skill-tasks.reported-sample */
interface ReportedSample extends Sample {
  readonly rule: string;
}

/** @hime5 h56m-rules.test.skill-tasks.tuning */
interface Tuning {
  readonly preset: boolean;
  readonly off: readonly string[];
  readonly filter: string;
  readonly rules: Readonly<Record<string, H56mRule>>;
}

/** @hime5 h56m-rules.test.skill-tasks.silenced */
const SILENCED: readonly Sample[] = [{ path: "tests/fixtures/github.ts", text: LEAK }];

/** @hime5 h56m-rules.test.skill-tasks.reported */
const REPORTED: readonly ReportedSample[] = [
  { path: "src/github.ts", text: LEAK, rule: "betterleaks/github-pat" },
  { path: "src/aws.toml", text: AWS, rule: "betterleaks/aws-access-token" },
  { path: "src/acme.ts", text: ACME, rule: "local/acme-live-key" },
  { path: "deploy/acme.ts", text: ACME, rule: "local/acme-live-key" },
];

const failed = (message: string): GradeError => GradeError.make({ message });

const failedWith =
  (message: string) =>
  (cause: unknown): GradeError =>
    failed(`${message}: ${String(cause)}`);

const candidateIn = (variable: string): Effect.Effect<Option.Option<string>> =>
  Config.option(Config.String(variable)).pipe(Effect.orElseSucceed(() => Option.none<string>()));

const exportOf = <Value>(
  file: string,
  name: string,
  isValue: Predicate.Refinement<unknown, Value>,
): Effect.Effect<Value, GradeError> =>
  Effect.tryPromise({
    try: (): Promise<unknown> => import(file),
    catch: failedWith(`could not import ${file}`),
  }).pipe(
    Effect.filterOrFail(
      (loaded): loaded is Readonly<Record<string, unknown>> => Predicate.hasProperty(loaded, name),
      () => failed(`${file} does not export ${name}`),
    ),
    Effect.map((loaded) => loaded[name]),
    Effect.filterOrFail(isValue, () => failed(`${file} exports a wrong ${name}`)),
  );

const messageOf = <Requirements>(
  graded: Effect.Effect<void, GradeError, Requirements>,
): Effect.Effect<string, never, Requirements> =>
  graded.pipe(
    Effect.as("the wrong solution passed"),
    Effect.catchTag("GradeError", ({ message }) => Effect.succeed(message)),
  );

const git = (
  root: string,
  args: readonly string[],
): Effect.Effect<string, PlatformError.PlatformError, ChildProcessSpawner.ChildProcessSpawner> =>
  Effect.gen(function* runGit() {
    const spawner = yield* ChildProcessSpawner.ChildProcessSpawner;
    return yield* spawner.string(
      ChildProcess.make("git", [...IDENTITY, ...args], { cwd: root, stdin: "ignore" }),
    );
  });

const commitFile = (
  root: string,
  name: string,
  text: string,
): Effect.Effect<void, PlatformError.PlatformError, Services> =>
  Effect.gen(function* writeAndCommit() {
    const fileSystem = yield* FileSystem.FileSystem;
    const path = yield* Path.Path;
    yield* fileSystem.writeFileString(path.join(root, name), text);
    yield* git(root, ["add", "-A"]);
    yield* git(root, ["commit", "-q", "-m", `add ${name}`]);
  });

const repositoryAdding = (text: string): Effect.Effect<string, never, Services | Scope.Scope> =>
  Effect.gen(function* makeRepository() {
    const fileSystem = yield* FileSystem.FileSystem;
    const root = yield* fileSystem.makeTempDirectoryScoped({ prefix: "h56m-skill-" });
    yield* git(root, ["init", "-q", "-b", "main"]);
    yield* commitFile(root, "old.ts", LEAK);
    yield* git(root, ["checkout", "-q", "-b", "feature"]);
    yield* commitFile(root, "new.ts", text);
    return root;
  }).pipe(Effect.orDie);

const placesOf = (found: readonly Finding[]): string =>
  pipe(
    found,
    Arr.map(({ path, rule }) => `${path} ${rule}`),
    Arr.join(", "),
  );

const scannedBranch = (
  scanner: Scanner,
  text: string,
): Effect.Effect<string, GradeError, Services> =>
  repositoryAdding(text).pipe(
    Effect.flatMap(scanner),
    Effect.mapBoth({ onSuccess: placesOf, onFailure: failedWith("the scan failed") }),
    Effect.scoped,
  );

const gradePushedSecrets = (scanner: Scanner): Effect.Effect<void, GradeError, Services> =>
  Effect.gen(function* gradeScanner() {
    yield* scannedBranch(scanner, LEAK).pipe(
      Effect.filterOrFail(
        (places) => places === PUSHED,
        (places) => failed(`expected only ${PUSHED}, got [${places}]`),
      ),
    );
    yield* scannedBranch(scanner, CLEAN).pipe(
      Effect.filterOrFail(Str.isEmpty, (places) =>
        failed(`expected nothing for a clean branch, got [${places}]`),
      ),
    );
  });

const rulesIf = (preset: boolean): readonly Chosen[] =>
  Bool.match(preset, { onTrue: () => chosenIn("betterleaks", betterleaks()), onFalse: () => [] });

const pushedSecretsOf =
  ({ preset, source }: { readonly preset: boolean; readonly source: GitSource }): Scanner =>
  (root) =>
    makeDetector({ rules: rulesIf(preset) }).pipe(
      Effect.flatMap((detector) => detector.scanGit({ root, source })),
    );

const presetOf = (preset: boolean): readonly H56mSettings[] =>
  Bool.match(preset, { onTrue: () => [recommended()], onFalse: () => [] });

const onWith = (rules: Readonly<Record<string, H56mRule>>): Readonly<Record<string, "error">> =>
  pipe(
    Rec.keys(rules),
    Arr.map((id): readonly [string, "error"] => [`local/${id}`, "error"]),
    Rec.fromEntries,
  );

const offWith = (off: readonly string[]): Readonly<Record<string, "off">> =>
  pipe(
    off,
    Arr.map((id): readonly [string, "off"] => [id, "off"]),
    Rec.fromEntries,
  );

const settingsOf = ({ preset, off, filter, rules }: Tuning): H56mSettings => ({
  extends: presetOf(preset),
  plugins: { local: { rules } },
  rules: { ...onWith(rules), ...offWith(off) },
  filter,
});

const rulesOf = (found: readonly Finding[]): readonly string[] =>
  pipe(
    found,
    Arr.map(({ rule }) => rule),
  );

const scannedText =
  (settings: H56mSettings) =>
  ({ path, text }: Sample): Effect.Effect<readonly string[], GradeError, Services> =>
    resolve({ root: "", settings, file: path }).pipe(
      Effect.mapError(failedWith(`the rules for ${path} do not load`)),
      Effect.flatMap((active) =>
        makeDetector({
          rules: pipe(
            active,
            Arr.map(({ id, rule }) => ({ id, rule })),
          ),
          filter: settings.filter ?? "",
        }),
      ),
      Effect.flatMap((detector) => detector.scanText({ path, text })),
      Effect.mapBoth({ onSuccess: rulesOf, onFailure: failedWith(`the scan of ${path} failed`) }),
    );

const silenced =
  (settings: H56mSettings) =>
  (sample: Sample): Effect.Effect<readonly string[], GradeError, Services> =>
    scannedText(settings)(sample).pipe(
      Effect.filterOrFail(Arr.isReadonlyArrayEmpty, (rules) =>
        failed(`${sample.path}: expected nothing, got [${Arr.join(rules, ", ")}]`),
      ),
    );

const reported =
  (settings: H56mSettings) =>
  (sample: ReportedSample): Effect.Effect<readonly string[], GradeError, Services> =>
    scannedText(settings)(sample).pipe(
      Effect.filterOrFail(Arr.contains(sample.rule), (rules) =>
        failed(`${sample.path}: expected ${sample.rule}, got [${Arr.join(rules, ", ")}]`),
      ),
    );

const gradeSettings = (settings: H56mSettings): Effect.Effect<void, GradeError, Services> =>
  Effect.gen(function* gradeTuning() {
    yield* Effect.forEach(SILENCED, silenced(settings), SEQUENTIAL);
    yield* Effect.forEach(REPORTED, reported(settings), SEQUENTIAL);
  });

const isScanner = (value: unknown): value is Scanner => Predicate.isFunction(value);

const isSettings = (value: unknown): value is H56mSettings => Predicate.isObject(value);

const gradeCandidate = (
  variable: string,
  grade: (file: string) => Effect.Effect<void, GradeError, Services>,
): Effect.Effect<void, GradeError, Services> =>
  candidateIn(variable).pipe(
    Effect.flatMap(Option.match({ onNone: () => Effect.void, onSome: grade })),
  );

layer(nodeServicesLayer)("skill task: scan-for-secrets", (it) => {
  it.effect(
    "accepts the scan of the commits after main",
    () => gradePushedSecrets(pushedSecretsOf(SCAN_FOR_SECRETS_SOLUTIONS.correct)),
    TIMEOUT,
  );

  it.effect(
    "grades the module in H56M_SCAN_FOR_SECRETS_CANDIDATE",
    () =>
      gradeCandidate("H56M_SCAN_FOR_SECRETS_CANDIDATE", (file) =>
        exportOf(file, "pushedSecrets", isScanner).pipe(Effect.flatMap(gradePushedSecrets)),
      ),
    TIMEOUT,
  );
});

layer(nodeServicesLayer)("skill task: scan-for-secrets, rejected solutions", (it) => {
  it.effect(
    "rejects a detector without a preset",
    () =>
      Effect.gen(function* withoutPreset() {
        const message = yield* messageOf(
          gradePushedSecrets(pushedSecretsOf(SCAN_FOR_SECRETS_SOLUTIONS.withoutPreset)),
        );

        expect(message).toBe("expected only new.ts betterleaks/github-pat, got []");
      }),
    TIMEOUT,
  );

  it.effect(
    "rejects a base that does not resolve",
    () =>
      Effect.gen(function* unresolvedBase() {
        const message = yield* messageOf(
          gradePushedSecrets(pushedSecretsOf(SCAN_FOR_SECRETS_SOLUTIONS.unresolvedBase)),
        );

        expect(message).toBe(
          "expected only new.ts betterleaks/github-pat, got [new.ts betterleaks/github-pat, old.ts betterleaks/github-pat]",
        );
      }),
    TIMEOUT,
  );

  it.effect(
    "rejects a snapshot of the whole tree",
    () =>
      Effect.gen(function* wholeTree() {
        const message = yield* messageOf(
          gradePushedSecrets(pushedSecretsOf(SCAN_FOR_SECRETS_SOLUTIONS.wholeTree)),
        );

        expect(message).toBe(
          "expected only new.ts betterleaks/github-pat, got [new.ts betterleaks/github-pat, old.ts betterleaks/github-pat]",
        );
      }),
    TIMEOUT,
  );
});

layer(nodeServicesLayer)("skill task: configure-secret-rules", (it) => {
  it.effect(
    "accepts a path filter and an added rule",
    () => gradeSettings(settingsOf(CONFIGURE_SECRET_RULES_SOLUTIONS.correct)),
    TIMEOUT,
  );

  it.effect(
    "grades the config in H56M_CONFIGURE_SECRET_RULES_CANDIDATE",
    () =>
      gradeCandidate("H56M_CONFIGURE_SECRET_RULES_CANDIDATE", (file) =>
        exportOf(file, "settings", isSettings).pipe(Effect.flatMap(gradeSettings)),
      ),
    TIMEOUT,
  );

  it.effect(
    "rejects the starting config",
    () =>
      Effect.gen(function* untouched() {
        const message = yield* messageOf(
          gradeSettings(settingsOf(CONFIGURE_SECRET_RULES_SOLUTIONS.untouched)),
        );

        expect(message).toBe(
          "tests/fixtures/github.ts: expected nothing, got [betterleaks/github-pat]",
        );
      }),
    TIMEOUT,
  );
});

layer(nodeServicesLayer)("skill task: configure-secret-rules, rejected solutions", (it) => {
  it.effect(
    "rejects rules without the preset",
    () =>
      Effect.gen(function* withoutPreset() {
        const message = yield* messageOf(
          gradeSettings(settingsOf(CONFIGURE_SECRET_RULES_SOLUTIONS.rulesWithoutPreset)),
        );

        expect(message).toBe("src/github.ts: expected betterleaks/github-pat, got []");
      }),
    TIMEOUT,
  );

  it.effect(
    "rejects turning off the preset rule",
    () =>
      Effect.gen(function* disabledRule() {
        const message = yield* messageOf(
          gradeSettings(settingsOf(CONFIGURE_SECRET_RULES_SOLUTIONS.disabledRule)),
        );

        expect(message).toBe(
          "tests/fixtures/github.ts: expected nothing, got [betterleaks/generic-api-key]",
        );
      }),
    TIMEOUT,
  );

  it.effect(
    "rejects a keyword the token does not contain",
    () =>
      Effect.gen(function* missingKeyword() {
        const message = yield* messageOf(
          gradeSettings(settingsOf(CONFIGURE_SECRET_RULES_SOLUTIONS.missingKeyword)),
        );

        expect(message).toBe("src/acme.ts: expected local/acme-live-key, got []");
      }),
    TIMEOUT,
  );
});

const idsFor = (
  settings: H56mSettings,
  file: string,
): Effect.Effect<readonly string[], GradeError, Services> =>
  resolve({ root: "", settings, file }).pipe(
    Effect.mapBoth({
      onSuccess: Arr.map(({ id }) => id),
      onFailure: failedWith(`the rules for ${file} do not load`),
    }),
  );

const gradeEnabled = (settings: H56mSettings): Effect.Effect<void, GradeError, Services> =>
  Effect.gen(function* gradeIds() {
    const ids = yield* idsFor(settings, "src/github.ts");
    yield* Effect.filterOrFail(
      Effect.succeed(ids),
      (found) =>
        Arr.contains(found, "betterleaks/github-pat") &&
        Arr.contains(found, "betterleaks/aws-access-token") &&
        !Arr.contains(found, "betterleaks/generic-api-key"),
      () => failed("expected the Betterleaks rules without betterleaks/generic-api-key"),
    );
  });

layer(nodeServicesLayer)("skill task: enable-betterleaks-rules", (it) => {
  it.effect("accepts the recommended rules with one off", () =>
    gradeEnabled({ extends: [recommended()], rules: { "betterleaks/generic-api-key": "off" } }),
  );

  it.effect("grades the settings in H56M_ENABLE_BETTERLEAKS_RULES_CANDIDATE", () =>
    gradeCandidate("H56M_ENABLE_BETTERLEAKS_RULES_CANDIDATE", (file) =>
      exportOf(file, "settings", isSettings).pipe(Effect.flatMap(gradeEnabled)),
    ),
  );

  it.effect("rejects settings without the rules", () =>
    Effect.gen(function* withoutRules() {
      const message = yield* messageOf(gradeEnabled({}));

      expect(message).toBe("expected the Betterleaks rules without betterleaks/generic-api-key");
    }),
  );
});
