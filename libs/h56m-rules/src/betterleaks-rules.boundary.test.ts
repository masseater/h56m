import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import { makeDetector } from "@r_masseater/h56m/detector";
import type { chosenIn } from "@r_masseater/h56m/detector";
import {
  Array as Arr,
  Effect,
  FileSystem,
  Option,
  Path,
  Record,
  Schema,
  String as Str,
  pipe,
} from "effect";
import { expect } from "vite-plus/test";

import { betterleaks } from "./betterleaks.ts";

type Chosen = ReturnType<typeof chosenIn>[number];

type Detector = Effect.Success<ReturnType<typeof makeDetector>>;

type Finding = Effect.Success<
  ReturnType<Effect.Success<ReturnType<typeof makeDetector>>["scanText"]>
>[number];

type H56mError = Effect.Error<ReturnType<typeof makeDetector>>;

/** @hime5 h56m-rules.test.betterleaks-rules.fixture */
const FIXTURE = "fixtures/betterleaks-rule-tests.json.gz";

/** @hime5 h56m-rules.test.betterleaks-rules.no-path */
const NO_PATH = "input";

/** @hime5 h56m-rules.test.betterleaks-rules.no-decoding */
const NO_DECODING = 0;

/** @hime5 h56m-rules.test.betterleaks-rules.sequential */
const SEQUENTIAL = { concurrency: 1 } as const;

/** @hime5 h56m-rules.test.betterleaks-rules.intended-overrides */
const INTENDED_OVERRIDES: ReadonlyMap<string, string> = new Map([
  ["generic-api-key/assignment", "clojars-api-token"],
  ["generic-credential-uri/true positive 8", "mongodb-connection-string"],
  ["gitlab-incoming-mail-address-token/true positive 4", "gitlab-incoming-mail-token"],
]);

/** @hime5 h56m-rules.test.betterleaks-rules.rule-test-schema */
const RuleTestSchema = Schema.Struct({
  rule: Schema.String,
  components: Schema.Array(Schema.String),
  name: Schema.String,
  match: Schema.Boolean,
  input: Schema.String,
  path: Schema.String,
  expect: Schema.Array(Schema.Struct({ secret: Schema.String })),
});

type RuleTest = typeof RuleTestSchema.Type;

/** @hime5 h56m-rules.test.betterleaks-rules.recorded-schema */
const Recorded = Schema.fromJsonString(
  Schema.Struct({ rules: Schema.Array(Schema.String), tests: Schema.Array(RuleTestSchema) }),
);

/** @hime5 h56m-rules.test.betterleaks-rules.outcome */
interface Outcome {
  readonly id: string;
  readonly want: readonly string[];
  readonly have: readonly string[];
}

const idOf = (test: RuleTest): string => `${test.rule}/${test.name}`;

const pathOf = (test: RuleTest): string => {
  if (Str.isEmpty(test.path)) {
    return NO_PATH;
  }
  return test.path;
};

/** @hime5 h56m-rules.test.betterleaks-rules.here */
const here = Effect.gen(function* here() {
  const path = yield* Path.Path;
  const file = yield* path.fromFileUrl(new URL(import.meta.url));
  return path.dirname(file);
});

/** @hime5 h56m-rules.test.betterleaks-rules.recorded */
const recorded = Effect.gen(function* recorded() {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const dir = yield* here;
  const bytes = yield* fileSystem.readFile(path.join(dir, "..", FIXTURE));
  const gzipped = new Blob([Uint8Array.from(bytes)]).stream();
  const text = yield* Effect.promise(() =>
    new Response(gzipped.pipeThrough(new DecompressionStream("gzip"))).text(),
  );
  return yield* Schema.decodeEffect(Recorded)(text);
});

const ruleOf = (id: string): Option.Option<Chosen["rule"]> =>
  Option.fromNullishOr(betterleaks().rules[id]);

const isolatedRules = (test: RuleTest): readonly Chosen[] =>
  pipe(
    ruleOf(test.rule),
    Option.map((rule): Chosen => {
      if (test.match) {
        return { id: test.rule, rule: { ...rule, skipReport: false } };
      }
      return { id: test.rule, rule };
    }),
    Option.toArray,
  );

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

const isolationKey = (test: RuleTest): string =>
  Arr.join([test.rule, String(test.match), ...test.components], "\n");

const wantOf = (test: RuleTest): readonly string[] =>
  Arr.sort(
    pipe(
      test.expect,
      Arr.map((each) => each.secret),
    ),
    Str.Order,
  );

const outcomeOf =
  (detector: Detector) =>
  (test: RuleTest): Effect.Effect<Outcome, H56mError> =>
    detector.scanText({ path: pathOf(test), text: test.input }).pipe(
      Effect.map((found) => ({
        id: idOf(test),
        want: wantOf(test),
        have: secretsOf(test.rule, found),
      })),
    );

const isolatedOutcomes = (
  group: Arr.NonEmptyReadonlyArray<RuleTest>,
): Effect.Effect<readonly Outcome[], H56mError> =>
  makeDetector({
    rules: isolatedRules(Arr.headNonEmpty(group)),
    maxDecodeDepth: NO_DECODING,
  }).pipe(Effect.flatMap((detector) => Effect.forEach(group, outcomeOf(detector), SEQUENTIAL)));

const differs = (outcome: Outcome): boolean =>
  !Arr.makeEquivalence(Str.Equivalence)(outcome.want, outcome.have);

/** @hime5 h56m-rules.test.betterleaks-rules.matches-every-rule-test */
const matchesEveryRuleTest = Effect.gen(function* matchesEveryRuleTest() {
  const { tests } = yield* recorded;
  const outcomes = yield* Effect.forEach(
    Record.values(Arr.groupBy(tests, isolationKey)),
    isolatedOutcomes,
    SEQUENTIAL,
  );

  expect(pipe(Arr.flatten(outcomes), Arr.filter(differs))).toStrictEqual([]);
});

const isReported = (test: RuleTest): boolean =>
  Arr.isReadonlyArrayNonEmpty(test.expect) &&
  !pipe(
    ruleOf(test.rule),
    Option.exists((rule) => rule.skipReport === true),
  );

const winnerOf = (test: RuleTest): string => {
  const override = INTENDED_OVERRIDES.get(idOf(test));
  return Option.getOrElse(Option.fromNullishOr(override), () => test.rule);
};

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

/** @hime5 h56m-rules.test.betterleaks-rules.keeps-every-rule-with-all-rules-on */
const keepsEveryRuleWithAllRulesOn = Effect.gen(function* keepsEveryRuleWithAllRulesOn() {
  const { tests } = yield* recorded;
  const { rules } = betterleaks();
  const detector = yield* makeDetector({
    rules: pipe(
      Record.toEntries(rules),
      Arr.map(([id, rule]): Chosen => ({ id, rule })),
    ),
    maxDecodeDepth: NO_DECODING,
  });
  const scanText = (test: RuleTest): Effect.Effect<readonly Finding[], H56mError> =>
    detector.scanText({ path: pathOf(test), text: test.input });
  const reported = pipe(tests, Arr.filter(isReported));
  const outcomes = yield* Effect.forEach(reported, precedenceOutcome(scanText), SEQUENTIAL);

  expect(pipe(outcomes, Arr.filter(differs))).toStrictEqual([]);
});

layer(nodeServicesLayer)("Betterleaks rule tests", (it) => {
  it.effect("reports every positive test with all rules on", () => keepsEveryRuleWithAllRulesOn);

  it.effect("matches every rule's own tests with the rule isolated", () => matchesEveryRuleTest);
});
