import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import {
  Array as Arr,
  Boolean as Bool,
  Config,
  Effect,
  FileSystem,
  Option,
  Path,
  Predicate,
  Schema,
  String as Str,
  pipe,
} from "effect";
import type { PlatformError, Scope } from "effect";
import { ChildProcess, ChildProcessSpawner } from "effect/process";
import { expect } from "vite-plus/test";

import type { Finding, GitSource, H56mConfig, H56mRule } from "#/config/index.ts";
import type { H56mError } from "#/errors.ts";
import { betterleaks } from "#/presets/index.ts";

import { makeDetector } from "./index.ts";
import type { Detector } from "./index.ts";
import {
  BLOCK_PUSHED_SECRETS_TASK,
  PUSHED_SECRETS_SOLUTIONS,
  TUNE_SECRET_RULES_SOLUTIONS,
  TUNE_SECRET_RULES_TASK,
} from "./skill-tasks.test.fixture.ts";

const taggedError = Schema.TaggedError;

class GradeError extends taggedError<GradeError, { readonly brand: unique symbol }>()(
  "GradeError",
  { message: Schema.String },
) {}

/** @hime5 h56m.test.skill-tasks.token */
const TOKEN = Arr.join(["ghp", "4Fq8sLm2Zt9Wn6Rb1Yc3Xv7Hk5Pd0Ja8Qe2T"], "_");

/** @hime5 h56m.test.skill-tasks.leak */
const LEAK = `export const token = "${TOKEN}";\n`;

/** @hime5 h56m.test.skill-tasks.clean */
const CLEAN = "export const answer = 42;\n";

/** @hime5 h56m.test.skill-tasks.aws */
const AWS = `aws_access_key_id = ${Arr.join(["AKIA", "Z7XQ2JN4VBD3KPLM"], "")}\n`;

/** @hime5 h56m.test.skill-tasks.acme */
const ACME = `const acme = "${Arr.join(["acme_live", "Ab3dEf6hIj9kLm2nOp5qRs8t"], "_")}";\n`;

/** @hime5 h56m.test.skill-tasks.pushed */
const PUSHED = "new.ts github-pat";

/** @hime5 h56m.test.skill-tasks.identity */
const IDENTITY = [
  "-c",
  "user.name=h56m",
  "-c",
  "user.email=h56m@example.invalid",
  "-c",
  "commit.gpgsign=false",
];

/** @hime5 h56m.test.skill-tasks.timeout */
const TIMEOUT = 120_000;

/** @hime5 h56m.test.skill-tasks.sequential */
const SEQUENTIAL = { concurrency: 1, discard: true } as const;

/** @hime5 h56m.test.skill-tasks.services */
type Services = ChildProcessSpawner.ChildProcessSpawner | FileSystem.FileSystem | Path.Path;

/** @hime5 h56m.test.skill-tasks.scanner */
type Scanner = (root: string) => Effect.Effect<readonly Finding[], H56mError>;

/** @hime5 h56m.test.skill-tasks.sample */
interface Sample {
  readonly path: string;
  readonly text: string;
}

/** @hime5 h56m.test.skill-tasks.reported-sample */
interface ReportedSample extends Sample {
  readonly rule: string;
}

/** @hime5 h56m.test.skill-tasks.tuning */
interface Tuning {
  readonly preset: boolean;
  readonly disabledRules: readonly string[];
  readonly filter: string;
  readonly rules: readonly H56mRule[];
}

/** @hime5 h56m.test.skill-tasks.silenced */
const SILENCED: readonly Sample[] = [{ path: "tests/fixtures/github.ts", text: LEAK }];

/** @hime5 h56m.test.skill-tasks.reported */
const REPORTED: readonly ReportedSample[] = [
  { path: "src/github.ts", text: LEAK, rule: "github-pat" },
  { path: "src/aws.toml", text: AWS, rule: "aws-access-token" },
  { path: "src/acme.ts", text: ACME, rule: "acme-live-key" },
  { path: "deploy/acme.ts", text: ACME, rule: "acme-live-key" },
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

const presetOf = (preset: boolean, disabledRules: readonly string[]): H56mConfig =>
  Bool.match(preset, {
    onTrue: (): H56mConfig => ({ extend: { path: betterleaks, disabledRules } }),
    onFalse: (): H56mConfig => ({}),
  });

const pushedSecretsOf =
  ({ preset, source }: { readonly preset: boolean; readonly source: GitSource }): Scanner =>
  (root) =>
    makeDetector(presetOf(preset, [])).pipe(
      Effect.flatMap((detector) => detector.scanGit({ root, source })),
    );

const configOf = ({ preset, disabledRules, filter, rules }: Tuning): H56mConfig => ({
  ...presetOf(preset, disabledRules),
  filter,
  rules,
});

const rulesOf = (found: readonly Finding[]): readonly string[] =>
  pipe(
    found,
    Arr.map(({ rule }) => rule),
  );

const scannedText = (
  detector: Detector,
  { path, text }: Sample,
): Effect.Effect<readonly string[], GradeError> =>
  detector
    .scanText({ path, text })
    .pipe(
      Effect.mapBoth({ onSuccess: rulesOf, onFailure: failedWith(`the scan of ${path} failed`) }),
    );

const silenced =
  (detector: Detector) =>
  (sample: Sample): Effect.Effect<readonly string[], GradeError> =>
    scannedText(detector, sample).pipe(
      Effect.filterOrFail(Arr.isReadonlyArrayEmpty, (rules) =>
        failed(`${sample.path}: expected nothing, got [${Arr.join(rules, ", ")}]`),
      ),
    );

const reported =
  (detector: Detector) =>
  (sample: ReportedSample): Effect.Effect<readonly string[], GradeError> =>
    scannedText(detector, sample).pipe(
      Effect.filterOrFail(Arr.contains(sample.rule), (rules) =>
        failed(`${sample.path}: expected ${sample.rule}, got [${Arr.join(rules, ", ")}]`),
      ),
    );

const gradeConfig = (config: H56mConfig): Effect.Effect<void, GradeError> =>
  Effect.gen(function* gradeTuning() {
    const detector = yield* makeDetector(config).pipe(
      Effect.mapError(failedWith("the config does not load")),
    );
    yield* Effect.forEach(SILENCED, silenced(detector), SEQUENTIAL);
    yield* Effect.forEach(REPORTED, reported(detector), SEQUENTIAL);
  });

const isScanner = (value: unknown): value is Scanner => Predicate.isFunction(value);

const isConfig = (value: unknown): value is H56mConfig => Predicate.isObject(value);

const gradeCandidate = (
  variable: string,
  grade: (file: string) => Effect.Effect<void, GradeError, Services>,
): Effect.Effect<void, GradeError, Services> =>
  candidateIn(variable).pipe(
    Effect.flatMap(Option.match({ onNone: () => Effect.void, onSome: grade })),
  );

layer(nodeServicesLayer)("block-pushed-secrets", (it) => {
  it.effect(
    "states the task",
    () =>
      Effect.sync(() => {
        expect(BLOCK_PUSHED_SECRETS_TASK).toContain("on top of main");
      }),
    TIMEOUT,
  );

  it.effect(
    "accepts the scan of the commits after main",
    () => gradePushedSecrets(pushedSecretsOf(PUSHED_SECRETS_SOLUTIONS.correct)),
    TIMEOUT,
  );

  it.effect(
    "grades the module in H56M_PUSHED_SECRETS_CANDIDATE",
    () =>
      gradeCandidate("H56M_PUSHED_SECRETS_CANDIDATE", (file) =>
        exportOf(file, "pushedSecrets", isScanner).pipe(Effect.flatMap(gradePushedSecrets)),
      ),
    TIMEOUT,
  );
});

layer(nodeServicesLayer)("block-pushed-secrets rejects", (it) => {
  it.effect(
    "rejects a detector without a preset",
    () =>
      Effect.gen(function* withoutPreset() {
        const message = yield* messageOf(
          gradePushedSecrets(pushedSecretsOf(PUSHED_SECRETS_SOLUTIONS.withoutPreset)),
        );

        expect(message).toBe("expected only new.ts github-pat, got []");
      }),
    TIMEOUT,
  );

  it.effect(
    "rejects a base that does not resolve",
    () =>
      Effect.gen(function* unresolvedBase() {
        const message = yield* messageOf(
          gradePushedSecrets(pushedSecretsOf(PUSHED_SECRETS_SOLUTIONS.unresolvedBase)),
        );

        expect(message).toBe(
          "expected only new.ts github-pat, got [new.ts github-pat, old.ts github-pat]",
        );
      }),
    TIMEOUT,
  );

  it.effect(
    "rejects a snapshot of the whole tree",
    () =>
      Effect.gen(function* wholeTree() {
        const message = yield* messageOf(
          gradePushedSecrets(pushedSecretsOf(PUSHED_SECRETS_SOLUTIONS.wholeTree)),
        );

        expect(message).toBe(
          "expected only new.ts github-pat, got [new.ts github-pat, old.ts github-pat]",
        );
      }),
    TIMEOUT,
  );
});

layer(nodeServicesLayer)("tune-secret-rules", (it) => {
  it.effect(
    "states the task",
    () =>
      Effect.sync(() => {
        expect(TUNE_SECRET_RULES_TASK).toContain("acme-live-key");
      }),
    TIMEOUT,
  );

  it.effect(
    "accepts a path filter and an added rule",
    () => gradeConfig(configOf(TUNE_SECRET_RULES_SOLUTIONS.correct)),
    TIMEOUT,
  );

  it.effect(
    "grades the config in H56M_SECRET_RULES_CANDIDATE",
    () =>
      gradeCandidate("H56M_SECRET_RULES_CANDIDATE", (file) =>
        exportOf(file, "config", isConfig).pipe(Effect.flatMap(gradeConfig)),
      ),
    TIMEOUT,
  );

  it.effect(
    "rejects the starting config",
    () =>
      Effect.gen(function* untouched() {
        const message = yield* messageOf(
          gradeConfig(configOf(TUNE_SECRET_RULES_SOLUTIONS.untouched)),
        );

        expect(message).toBe("tests/fixtures/github.ts: expected nothing, got [github-pat]");
      }),
    TIMEOUT,
  );
});

layer(nodeServicesLayer)("tune-secret-rules rejects", (it) => {
  it.effect(
    "rejects rules without the preset",
    () =>
      Effect.gen(function* withoutPreset() {
        const message = yield* messageOf(
          gradeConfig(configOf(TUNE_SECRET_RULES_SOLUTIONS.rulesWithoutPreset)),
        );

        expect(message).toBe("src/github.ts: expected github-pat, got []");
      }),
    TIMEOUT,
  );

  it.effect(
    "rejects turning off the preset rule",
    () =>
      Effect.gen(function* disabledRule() {
        const message = yield* messageOf(
          gradeConfig(configOf(TUNE_SECRET_RULES_SOLUTIONS.disabledRule)),
        );

        expect(message).toBe("tests/fixtures/github.ts: expected nothing, got [generic-api-key]");
      }),
    TIMEOUT,
  );

  it.effect(
    "rejects a keyword the token does not contain",
    () =>
      Effect.gen(function* missingKeyword() {
        const message = yield* messageOf(
          gradeConfig(configOf(TUNE_SECRET_RULES_SOLUTIONS.missingKeyword)),
        );

        expect(message).toBe("src/acme.ts: expected acme-live-key, got []");
      }),
    TIMEOUT,
  );
});
