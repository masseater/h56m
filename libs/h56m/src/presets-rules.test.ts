import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import {
  Array as Arr,
  Effect,
  FileSystem,
  Option,
  Path,
  Schema,
  String as Str,
  pipe,
} from "effect";
import { parse } from "smol-toml";
import { expect } from "vite-plus/test";

import type { DetectorConfig, Finding, H56mRule } from "#/config/index.ts";
import { detectorOf } from "#/detector.ts";
import type { H56mError } from "#/errors.ts";

import { betterleaks } from "./presets/index.ts";

/**
 * Compressed recording of the Betterleaks rule tests, kept next to the test so the upstream cases
 * run offline.
 * @hime5 h56m.test.presets-rules.fixture
 */
const FIXTURE = "presets/fixtures/betterleaks-rule-tests.json.gz";

/**
 * File name to scan under when an upstream rule test gives no path of its own.
 * @hime5 h56m.test.presets-rules.no-path
 */
const NO_PATH = "input";

/**
 * Decode depth that turns decoding off, so each rule sees its test input exactly as written.
 * @hime5 h56m.test.presets-rules.no-decoding
 */
const NO_DECODING = 0;

/**
 * Time allowed for running every upstream rule test, which scans thousands of inputs one by one.
 * @hime5 h56m.test.presets-rules.timeout
 */
const TIMEOUT = 1_200_000;

/**
 * Runs the rule tests one at a time so the native scanner is not flooded with parallel detectors.
 * @hime5 h56m.test.presets-rules.sequential
 */
const SEQUENTIAL = { concurrency: 1 } as const;

/**
 * Upstream test cases where a more specific rule is meant to win over the rule the test belongs to,
 * with that winning rule.
 * @hime5 h56m.test.presets-rules.intended-overrides
 */
const INTENDED_OVERRIDES: ReadonlyMap<string, string> = new Map([
  ["generic-api-key/assignment", "clojars-api-token"],
  ["generic-credential-uri/true positive 8", "mongodb-connection-string"],
  ["gitlab-incoming-mail-address-token/true positive 4", "gitlab-incoming-mail-token"],
]);

/**
 * Shape of one recorded upstream rule test: its rule, the rules it needs, its input and path, and
 * the secrets it expects.
 */
const RuleTestSchema = Schema.Struct({
  rule: Schema.String,
  components: Schema.Array(Schema.String),
  name: Schema.String,
  match: Schema.Boolean,
  input: Schema.String,
  path: Schema.String,
  expect: Schema.Array(Schema.Struct({ secret: Schema.String })),
});

/** One recorded upstream rule test after decoding. */
type RuleTest = typeof RuleTestSchema.Type;

/** Decodes the recorded fixture JSON into the list of all rule ids and all their tests. */
const Recorded = Schema.fromJsonString(
  Schema.Struct({ rules: Schema.Array(Schema.String), tests: Schema.Array(RuleTestSchema) }),
);

/** Part of the Betterleaks preset TOML the tests read: its rule definitions keyed by field. */
const PresetFile = Schema.Struct({
  rules: Schema.Array(Schema.Record(Schema.String, Schema.Unknown)),
});

/** What one test expected and what the scan found, compared to spot a mismatch. */
interface Outcome {
  readonly id: string;
  readonly want: readonly string[];
  readonly have: readonly string[];
}

/** Names a rule test by its rule and its case name, as the overrides and failure reports do. */
const idOf = (test: RuleTest): string => `${test.rule}/${test.name}`;

/** Gives the path to scan a rule test under, falling back when the test has none. */
const pathOf = (test: RuleTest): string => {
  if (Str.isEmpty(test.path)) {
    return NO_PATH;
  }
  return test.path;
};

/**
 * Folder of this test file, where the recorded fixture is found.
 * @hime5 h56m.test.presets-rules.here
 */
const here = Effect.gen(function* here() {
  const path = yield* Path.Path;
  const file = yield* path.fromFileUrl(new URL(import.meta.url));
  return path.dirname(file);
});

/**
 * Reads and decompresses the recorded upstream rule tests.
 * @hime5 h56m.test.presets-rules.recorded
 */
const recorded = Effect.gen(function* recorded() {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const dir = yield* here;
  const bytes = yield* fileSystem.readFile(path.join(dir, FIXTURE));
  const gzipped = new Blob([Uint8Array.from(bytes)]).stream();
  const text = yield* Effect.promise(() =>
    new Response(gzipped.pipeThrough(new DecompressionStream("gzip"))).text(),
  );
  return yield* Schema.decodeEffect(Recorded)(text);
});

/**
 * Reads the rule definitions of the shipped Betterleaks preset, keyed by rule id.
 * @hime5 h56m.test.presets-rules.preset-rules
 */
const presetRules = Effect.gen(function* presetRules() {
  const fileSystem = yield* FileSystem.FileSystem;
  const text = yield* fileSystem.readFileString(betterleaks);
  const preset = yield* Schema.decodeUnknownEffect(PresetFile)(parse(text));
  return new Map(
    pipe(
      preset.rules,
      Arr.map((rule): readonly [string, Readonly<Record<string, unknown>>] => [
        String(rule["id"]),
        rule,
      ]),
    ),
  );
});

/** Every rule id and every rule definition, needed to turn all but one rule off. */
interface Isolation {
  readonly rules: readonly string[];
  readonly definitions: ReadonlyMap<string, Readonly<Record<string, unknown>>>;
}

/**
 * Builds a detector config that keeps only a test's rule and the rules it is composed of, reporting
 * the rule even when the preset hides it.
 */
const isolatedConfig =
  ({ rules, definitions }: Isolation) =>
  (test: RuleTest): DetectorConfig => {
    const kept = new Set([test.rule, ...test.components]);
    const disabledRules = pipe(
      rules,
      Arr.filter((id) => !kept.has(id)),
    );
    const own = pipe(
      Option.fromNullishOr(definitions.get(test.rule)),
      Option.filter(() => test.match),
      Option.map((rule): H56mRule => ({ ...rule, id: test.rule, skipReport: false })),
      Option.toArray,
    );
    return {
      extend: { path: betterleaks, disabledRules },
      maxDecodeDepth: NO_DECODING,
      rules: own,
    };
  };

/** Lists, sorted, the secrets a given rule found. */
const secretsOf = (
  rule: string,
  found: readonly { readonly rule: string; readonly secret: string }[],
): readonly string[] =>
  Arr.sort(
    pipe(
      found,
      Arr.filter((each) => each.rule === rule),
      Arr.map((each) => each.secret),
    ),
    Str.Order,
  );

/**
 * Scans a test's input with only its rule on and pairs the expected secrets with the ones found.
 */
const isolatedOutcome =
  (isolation: Isolation) =>
  (test: RuleTest): Effect.Effect<Outcome, H56mError> =>
    detectorOf(isolatedConfig(isolation)(test)).pipe(
      Effect.flatMap((detector) => detector.scanText({ path: pathOf(test), text: test.input })),
      Effect.map((found) => ({
        id: idOf(test),
        want: Arr.sort(
          pipe(
            test.expect,
            Arr.map((each) => each.secret),
          ),
          Str.Order,
        ),
        have: secretsOf(test.rule, found),
      })),
    );

/** Tells whether a test found other secrets or rules than it expected. */
const differs = (outcome: Outcome): boolean =>
  !Arr.makeEquivalence(Str.Equivalence)(outcome.want, outcome.have);

/**
 * Checks that each rule, run alone, finds exactly the secrets its upstream tests expect.
 * @hime5 h56m.test.presets-rules.matches-every-rule-test
 */
const matchesEveryRuleTest = Effect.gen(function* matchesEveryRuleTest() {
  const { rules, tests } = yield* recorded;
  const definitions = yield* presetRules;
  const outcomes = yield* Effect.forEach(
    tests,
    isolatedOutcome({ rules, definitions }),
    SEQUENTIAL,
  );

  expect(pipe(outcomes, Arr.filter(differs))).toStrictEqual([]);
});

/**
 * Tells whether a test expects a finding from a rule the preset reports, so that the precedence
 * check applies to it.
 */
const isReported =
  (definitions: ReadonlyMap<string, Readonly<Record<string, unknown>>>) =>
  (test: RuleTest): boolean =>
    Arr.isReadonlyArrayNonEmpty(test.expect) &&
    !pipe(
      Option.fromNullishOr(definitions.get(test.rule)),
      Option.exists((rule) => rule["skipReport"] === true),
    );

/**
 * Gives the rule that should report a test's secret, which is the test's own rule unless an
 * intended override names another.
 */
const winnerOf = (test: RuleTest): string => {
  const override = INTENDED_OVERRIDES.get(idOf(test));
  return Option.getOrElse(Option.fromNullishOr(override), () => test.rule);
};

/**
 * Scans a test with every rule on and checks that the rule meant to win is the one that reported
 * it.
 */
const precedenceOutcome =
  (scanText: (test: RuleTest) => Effect.Effect<readonly { readonly rule: string }[], H56mError>) =>
  (test: RuleTest): Effect.Effect<Outcome, H56mError> =>
    Effect.map(scanText(test), (found) => {
      const winner = winnerOf(test);
      const have = pipe(
        found,
        Arr.map((each) => each.rule),
        Arr.filter((rule) => rule === winner),
        Arr.dedupe,
      );
      return { id: idOf(test), want: [winner], have };
    });

/**
 * Checks that with the whole preset on, each positive upstream test is still reported by the rule
 * meant to report it.
 * @hime5 h56m.test.presets-rules.keeps-every-rule-with-all-rules-on
 */
const keepsEveryRuleWithAllRulesOn = Effect.gen(function* keepsEveryRuleWithAllRulesOn() {
  const { tests } = yield* recorded;
  const definitions = yield* presetRules;
  const detector = yield* detectorOf({
    extend: { path: betterleaks },
    maxDecodeDepth: NO_DECODING,
  });
  const scanText = (test: RuleTest): Effect.Effect<readonly Finding[], H56mError> =>
    detector.scanText({ path: pathOf(test), text: test.input });
  const reported = pipe(tests, Arr.filter(isReported(definitions)));
  const outcomes = yield* Effect.forEach(reported, precedenceOutcome(scanText), SEQUENTIAL);

  expect(pipe(outcomes, Arr.filter(differs))).toStrictEqual([]);
});

layer(nodeServicesLayer)("Betterleaks rule tests", (it) => {
  it.effect(
    "reports every positive test with all rules on",
    () => keepsEveryRuleWithAllRulesOn,
    TIMEOUT,
  );

  it.effect(
    "matches every rule's own tests with the rule isolated",
    () => matchesEveryRuleTest,
    TIMEOUT,
  );
});
