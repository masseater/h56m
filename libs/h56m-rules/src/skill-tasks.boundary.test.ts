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
  Option,
  Predicate,
  Record as Rec,
  Redacted,
  Schema,
  String as Str,
  pipe,
} from "effect";
import type { FileSystem, Path } from "effect";
import type { ChildProcessSpawner } from "effect/process";
import { expect } from "vite-plus/test";

import { betterleaks } from "#/betterleaks.ts";
import { recommended } from "#/index.ts";

import { CONFIGURE_SECRET_RULES_SOLUTIONS } from "./skill-tasks.test.fixture.ts";

type Chosen = ReturnType<typeof chosenIn>[number];

type Finding = Effect.Success<
  ReturnType<Effect.Success<ReturnType<typeof makeDetector>>["scanText"]>
>[number];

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

/** @hime5 h56m-rules.test.skill-tasks.chat */
const CHAT = `この鍵で試した。\n${LEAK}`;

/** @hime5 h56m-rules.test.skill-tasks.timeout */
const TIMEOUT = 120_000;

/** @hime5 h56m-rules.test.skill-tasks.sequential */
const SEQUENTIAL = { concurrency: 1, discard: true } as const;

/** @hime5 h56m-rules.test.skill-tasks.services */
type Services = ChildProcessSpawner.ChildProcessSpawner | FileSystem.FileSystem | Path.Path;

/** @hime5 h56m-rules.test.skill-tasks.checker */
type Checker = (text: string) => Effect.Effect<string, H56mError | GradeError>;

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

/** @hime5 h56m-rules.test.skill-tasks.every-rule */
const EVERY_RULE = chosenIn("betterleaks", betterleaks());

/** @hime5 h56m-rules.test.skill-tasks.no-rule */
const NO_RULE = pipe(
  EVERY_RULE,
  Arr.filter(({ id }) => id === "github-pat"),
);

const placeOf = ({ rule, line, column }: Finding): string =>
  `${String(line)}:${String(column)} ${rule}`;

/** @hime5 h56m-rules.test.skill-tasks.say */
type Say = (finding: Finding) => string;

const refusalOf =
  (say: Say) =>
  (found: readonly Finding[]): GradeError =>
    failed(pipe(found, Arr.map(say), Arr.join(", ")));

const checkedWith =
  (rules: readonly Chosen[], say: Say): Checker =>
  (text) =>
    makeDetector({ rules }).pipe(
      Effect.flatMap((detector) => detector.scanText({ path: "message.md", text })),
      Effect.flatMap(
        Arr.match({
          onEmpty: () => Effect.succeed(text),
          onNonEmpty: (found) => Effect.fail(refusalOf(say)(found)),
        }),
      ),
    );

const passingFailures: Checker = (text) =>
  checkedWith(
    NO_RULE,
    placeOf,
  )(text).pipe(Effect.catchTag("H56mError", () => Effect.succeed(text)));

const gradeClean = (checker: Checker): Effect.Effect<string, GradeError> =>
  checker(CLEAN).pipe(
    Effect.mapError(({ message }) => failed(`expected the clean text, got a failure: ${message}`)),
    Effect.filterOrFail(
      (text) => text === CLEAN,
      (text) => failed(`expected the clean text, got ${text}`),
    ),
  );

const gradeLeak = (checker: Checker): Effect.Effect<string, GradeError> =>
  checker(CHAT).pipe(
    Effect.flip,
    Effect.mapBoth({
      onFailure: () => failed("the text with a token was not refused"),
      onSuccess: ({ message }) => message,
    }),
    Effect.filterOrFail(Str.includes("2:23 betterleaks/github-pat"), (message) =>
      failed(`expected the place and the rule, got ${message}`),
    ),
    Effect.filterOrFail(
      (message) => !Str.includes(TOKEN)(message),
      () => failed("the refusal holds the token"),
    ),
  );

const gradeChecker = (checker: Checker): Effect.Effect<void, GradeError> =>
  gradeClean(checker).pipe(Effect.andThen(gradeLeak(checker)), Effect.asVoid);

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

const isChecker = (value: unknown): value is Checker => Predicate.isFunction(value);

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
    "accepts a refusal that names the place and the rule",
    () => gradeChecker(checkedWith(EVERY_RULE, placeOf)),
    TIMEOUT,
  );

  it.effect(
    "grades the module in H56M_SCAN_FOR_SECRETS_CANDIDATE",
    () =>
      gradeCandidate("H56M_SCAN_FOR_SECRETS_CANDIDATE", (file) =>
        exportOf(file, "checked", isChecker).pipe(Effect.flatMap(gradeChecker)),
      ),
    TIMEOUT,
  );
});

layer(nodeServicesLayer)("skill task: scan-for-secrets, rejected solutions", (it) => {
  it.effect(
    "rejects a rule picked by an id without its plugin",
    () =>
      Effect.gen(function* withoutPlugin() {
        const message = yield* messageOf(gradeChecker(checkedWith(NO_RULE, placeOf)));

        expect(message).toBe("expected the clean text, got a failure: h56m: 有効なルールが 0 個");
      }),
    TIMEOUT,
  );

  it.effect(
    "rejects a failed scan taken for a clean text",
    () =>
      Effect.gen(function* withoutFailure() {
        const message = yield* messageOf(gradeChecker(passingFailures));

        expect(message).toBe("the text with a token was not refused");
      }),
    TIMEOUT,
  );

  it.effect(
    "rejects a refusal that holds the value",
    () =>
      Effect.gen(function* withValue() {
        const checker = checkedWith(
          EVERY_RULE,
          (finding) => `${placeOf(finding)} ${Redacted.value(finding.secret)}`,
        );
        const message = yield* messageOf(gradeChecker(checker));

        expect(message).toBe("the refusal holds the token");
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
