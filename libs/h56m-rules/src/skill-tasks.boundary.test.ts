import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import { h56m } from "@r_masseater/h56m";
import { chosenIn, makeDetector } from "@r_masseater/h56m/detector";
import { lintFiles } from "@r_masseater/vpa-lintframe/testing";
import {
  Array as Arr,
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
import { expect } from "vite-plus/test";

import { betterleaks } from "#/betterleaks.ts";
import { recommended } from "#/index.ts";

import { CONFIGURE_SECRET_RULES_SOLUTIONS } from "./skill-tasks.test.fixture.ts";

type Chosen = ReturnType<typeof chosenIn>[number];

type Finding = Effect.Success<
  ReturnType<Effect.Success<ReturnType<typeof makeDetector>>["scanText"]>
>[number];

type H56mError = Effect.Error<ReturnType<typeof makeDetector>>;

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

/** @hime5 h56m-rules.test.skill-tasks.generic */
const GENERIC = `const api_key = "${Arr.join(["q7Zt3Kx9", "Vb2Nw8Rm5Lp1Hd6S"], "")}";\n`;

/** @hime5 h56m-rules.test.skill-tasks.chat */
const CHAT = `この鍵で試した。\n${LEAK}`;

/** @hime5 h56m-rules.test.skill-tasks.sequential */
const SEQUENTIAL = { concurrency: 1, discard: true } as const;

type Services = Effect.Services<ReturnType<typeof lintFiles>>;

/** @hime5 h56m-rules.test.skill-tasks.checker */
type Checker = (text: string) => Effect.Effect<string, H56mError | GradeError>;

/** @hime5 h56m-rules.test.skill-tasks.sample */
interface Sample {
  readonly path: string;
  readonly text: string;
  readonly rule: Option.Option<string>;
}

/** @hime5 h56m-rules.test.skill-tasks.tuned */
const TUNED: readonly Sample[] = [
  { path: "tests/fixtures/github.ts", text: LEAK, rule: Option.none() },
  { path: "src/github.ts", text: LEAK, rule: Option.some("betterleaks/github-pat") },
  { path: "src/aws.toml", text: AWS, rule: Option.some("betterleaks/aws-access-token") },
  { path: "src/acme.ts", text: ACME, rule: Option.some("local/acme-live-key") },
  { path: "deploy/acme.ts", text: ACME, rule: Option.some("local/acme-live-key") },
];

/** @hime5 h56m-rules.test.skill-tasks.enabled */
const ENABLED: readonly Sample[] = [
  { path: "src/generic.ts", text: GENERIC, rule: Option.none() },
  { path: "src/github.ts", text: LEAK, rule: Option.some("betterleaks/github-pat") },
  { path: "src/aws.toml", text: AWS, rule: Option.some("betterleaks/aws-access-token") },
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

const withPreset = (settings: H56mSettings): H56mSettings => ({
  extends: [recommended()],
  ...settings,
});

const gradeSample =
  (rulesIn: (path: string) => readonly string[]) =>
  ({ path, rule }: Sample): Effect.Effect<void, GradeError> => {
    const found = rulesIn(path);
    const fits = Option.match(rule, {
      onNone: () => Arr.isReadonlyArrayEmpty(found),
      onSome: (wanted) => Arr.contains(found, wanted),
    });
    const expected = Option.getOrElse(rule, () => "nothing");
    return Effect.when(
      failed(`${path}: expected ${expected}, got [${Arr.join(found, ", ")}]`),
      Effect.succeed(!fits),
    ).pipe(Effect.asVoid);
  };

const gradeSettings =
  (samples: readonly Sample[]) =>
  (settings: H56mSettings): Effect.Effect<void, GradeError, Services> => {
    const files = Rec.fromIterableWith(samples, ({ path, text }) => [path, text]);
    return lintFiles(h56m(), { files, settings }).pipe(
      Effect.mapError(failedWith("the scan failed")),
      Effect.flatMap((findings) => {
        const rulesIn = (path: string): readonly string[] =>
          pipe(
            findings,
            Arr.filter(({ file }) => file === path),
            Arr.map(({ rule }) => rule),
          );
        return Effect.forEach(samples, gradeSample(rulesIn), SEQUENTIAL);
      }),
    );
  };

const gradeTuned = gradeSettings(TUNED);

const gradeEnabled = gradeSettings(ENABLED);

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
  it.effect("accepts a refusal that names the place and the rule", () =>
    gradeChecker(checkedWith(EVERY_RULE, placeOf)),
  );

  it.effect("grades the module in H56M_SCAN_FOR_SECRETS_CANDIDATE", () =>
    gradeCandidate("H56M_SCAN_FOR_SECRETS_CANDIDATE", (file) =>
      exportOf(file, "checked", isChecker).pipe(Effect.flatMap(gradeChecker)),
    ),
  );
});

layer(nodeServicesLayer)("skill task: scan-for-secrets, rejected solutions", (it) => {
  it.effect("rejects a rule picked by an id without its plugin", () =>
    Effect.gen(function* withoutPlugin() {
      const message = yield* messageOf(gradeChecker(checkedWith(NO_RULE, placeOf)));

      expect(message).toBe("expected the clean text, got a failure: h56m: 有効なルールが 0 個");
    }),
  );

  it.effect("rejects a failed scan taken for a clean text", () =>
    Effect.gen(function* withoutFailure() {
      const message = yield* messageOf(gradeChecker(passingFailures));

      expect(message).toBe("the text with a token was not refused");
    }),
  );

  it.effect("rejects a refusal that holds the value", () =>
    Effect.gen(function* withValue() {
      const checker = checkedWith(
        EVERY_RULE,
        (finding) => `${placeOf(finding)} ${Redacted.value(finding.secret)}`,
      );
      const message = yield* messageOf(gradeChecker(checker));

      expect(message).toBe("the refusal holds the token");
    }),
  );
});

layer(nodeServicesLayer)("skill task: configure-secret-rules", (it) => {
  it.effect("accepts a filter for the fixtures and an added rule", () =>
    gradeTuned(withPreset(CONFIGURE_SECRET_RULES_SOLUTIONS.filter)),
  );

  it.effect("accepts ignores for the fixtures and an added rule", () =>
    gradeTuned(withPreset(CONFIGURE_SECRET_RULES_SOLUTIONS.ignores)),
  );

  it.effect("accepts overrides for the fixtures and an added rule", () =>
    gradeTuned(withPreset(CONFIGURE_SECRET_RULES_SOLUTIONS.overrides)),
  );

  it.effect("grades the config in H56M_CONFIGURE_SECRET_RULES_CANDIDATE", () =>
    gradeCandidate("H56M_CONFIGURE_SECRET_RULES_CANDIDATE", (file) =>
      exportOf(file, "settings", isSettings).pipe(Effect.flatMap(gradeTuned)),
    ),
  );

  it.effect("rejects the starting config", () =>
    Effect.gen(function* untouched() {
      const message = yield* messageOf(gradeTuned(withPreset({})));

      expect(message).toBe(
        "tests/fixtures/github.ts: expected nothing, got [betterleaks/github-pat]",
      );
    }),
  );
});

layer(nodeServicesLayer)("skill task: configure-secret-rules, rejected solutions", (it) => {
  it.effect("rejects rules without the preset", () =>
    Effect.gen(function* withoutPreset() {
      const message = yield* messageOf(gradeTuned(CONFIGURE_SECRET_RULES_SOLUTIONS.filter));

      expect(message).toBe("src/github.ts: expected betterleaks/github-pat, got []");
    }),
  );

  it.effect("rejects turning off the preset rule", () =>
    Effect.gen(function* disabledRule() {
      const message = yield* messageOf(
        gradeTuned(withPreset(CONFIGURE_SECRET_RULES_SOLUTIONS.disabledRule)),
      );

      expect(message).toBe(
        "tests/fixtures/github.ts: expected nothing, got [betterleaks/generic-api-key]",
      );
    }),
  );

  it.effect("rejects a keyword the token does not contain", () =>
    Effect.gen(function* missingKeyword() {
      const message = yield* messageOf(
        gradeTuned(withPreset(CONFIGURE_SECRET_RULES_SOLUTIONS.missingKeyword)),
      );

      expect(message).toBe("src/acme.ts: expected local/acme-live-key, got []");
    }),
  );
});

layer(nodeServicesLayer)("skill task: enable-betterleaks-rules", (it) => {
  it.effect("accepts the recommended rules with one off", () =>
    gradeEnabled(withPreset({ rules: { "betterleaks/generic-api-key": "off" } })),
  );

  it.effect("grades the settings in H56M_ENABLE_BETTERLEAKS_RULES_CANDIDATE", () =>
    gradeCandidate("H56M_ENABLE_BETTERLEAKS_RULES_CANDIDATE", (file) =>
      exportOf(file, "settings", isSettings).pipe(Effect.flatMap(gradeEnabled)),
    ),
  );

  it.effect("rejects settings without the rules", () =>
    Effect.gen(function* withoutRules() {
      const message = yield* messageOf(gradeEnabled({}));

      expect(message).toBe("src/github.ts: expected betterleaks/github-pat, got []");
    }),
  );

  it.effect("rejects the recommended rules as they are", () =>
    Effect.gen(function* withEveryRule() {
      const message = yield* messageOf(gradeEnabled(withPreset({})));

      expect(message).toBe("src/generic.ts: expected nothing, got [betterleaks/generic-api-key]");
    }),
  );
});
