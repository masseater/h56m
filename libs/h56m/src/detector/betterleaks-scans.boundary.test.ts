import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import {
  Array as Arr,
  Effect,
  FileSystem,
  Option,
  Path,
  Predicate,
  Record,
  Redacted,
  Schema,
  String as Str,
  pipe,
} from "effect";
import { parse } from "smol-toml";
import { expect } from "vite-plus/test";

import type { EngineConfig, EngineRule } from "#/native.ts";
import { SecretSchema } from "#/secret.ts";
import type { Secret } from "#/secret.ts";

import { detectorOf } from "./detector.ts";
import type { Detector } from "./detector.ts";

/** @hime5 h56m.test.betterleaks-scans.fixture */
const FIXTURE = "fixtures/betterleaks-scans.json.gz";

/** @hime5 h56m.test.betterleaks-scans.known-failures */
const KNOWN = "fixtures/betterleaks-scans-known-failures.txt";

/** @hime5 h56m.test.betterleaks-scans.allow-signatures */
const ALLOW_SIGNATURES = {
  option: "allow signatures",
  defaults: ["betterleaks:allow", "gitleaks:allow"],
};

/** @hime5 h56m.test.betterleaks-scans.no-path */
const NO_PATH = "input";

/** @hime5 h56m.test.betterleaks-scans.first-line */
const FIRST_LINE = 1;

/** @hime5 h56m.test.betterleaks-scans.nowhere */
const NOWHERE = 0;

/** @hime5 h56m.test.betterleaks-scans.sequential */
const SEQUENTIAL = { concurrency: 1 } as const;

/** @hime5 h56m.test.betterleaks-scans.expected-schema */
const ExpectedSchema = Schema.Struct({
  rule: Schema.String,
  secret: Schema.String,
  line: Schema.Int,
  column: Schema.Int,
  endLine: Schema.Int,
  endColumn: Schema.Int,
});

type Expected = typeof ExpectedSchema.Type;

/** @hime5 h56m.test.betterleaks-scans.scan-schema */
const ScanSchema = Schema.Struct({
  id: Schema.String,
  config: Schema.String,
  maxDecodeDepth: Schema.Int,
  unsupported: Schema.Array(Schema.String),
  raw: Schema.String,
  path: Schema.String,
  startLine: Schema.Int,
  columnOffset: Schema.Int,
  expect: Schema.Array(ExpectedSchema),
});

type Scan = typeof ScanSchema.Type;

/** @hime5 h56m.test.betterleaks-scans.recorded-schema */
const Recorded = Schema.fromJsonString(
  Schema.Struct({
    configs: Schema.Record(Schema.String, Schema.String),
    scans: Schema.Array(ScanSchema),
  }),
);

/** @hime5 h56m.test.betterleaks-scans.outcome */
interface Outcome {
  readonly id: string;
  readonly want: readonly string[];
  readonly have: readonly string[];
}

const keyOf = (found: Expected): string => {
  if (Str.isEmpty(found.secret) && found.line === NOWHERE) {
    return `${found.rule}|`;
  }
  return `${found.rule}|${found.secret}|${String(found.line)}:${String(found.column)}-${String(found.endLine)}:${String(found.endColumn)}`;
};

const secretOf = ({ secret }: Secret): string => Redacted.value(secret);

const isPathOnly = (found: Secret): boolean =>
  Str.isEmpty(secretOf(found)) && found.line === FIRST_LINE && found.endColumn === NOWHERE;

const shiftOf = (scan: Scan): number => Math.max(scan.startLine, FIRST_LINE) - FIRST_LINE;

const offsetOn = (scan: Scan, line: number): number =>
  Number(line === FIRST_LINE) * scan.columnOffset;

const expectedOf =
  (scan: Scan) =>
  (found: Secret): Expected => {
    if (isPathOnly(found)) {
      return {
        rule: found.rule,
        secret: "",
        line: NOWHERE,
        column: NOWHERE,
        endLine: NOWHERE,
        endColumn: NOWHERE,
      };
    }
    return {
      rule: found.rule,
      secret: secretOf(found),
      line: found.line + shiftOf(scan),
      column: found.column + offsetOn(scan, found.line),
      endLine: found.endLine + shiftOf(scan),
      endColumn: found.endColumn + offsetOn(scan, found.endLine),
    };
  };

/** @hime5 h56m.test.betterleaks-scans.encoder */
const ENCODER = new TextEncoder();

/** @hime5 h56m.test.betterleaks-scans.decoder */
const DECODER = new TextDecoder();

/** @hime5 h56m.test.betterleaks-scans.coerced */
const COERCED = "\uFFFD";

/** @hime5 h56m.test.betterleaks-scans.one-byte */
const ONE_BYTE = "?";

/** @hime5 h56m.test.betterleaks-scans.line-start */
const LINE_START = 0;

const unitsIn = (text: string, bytes: number): number => {
  const encoded = ENCODER.encode(Str.replaceAll(COERCED, ONE_BYTE)(text));
  return DECODER.decode(encoded.slice(LINE_START, bytes)).length;
};

const lineText = (scan: Scan, line: number): string =>
  pipe(
    Str.split("\n")(scan.raw),
    Arr.get(line - shiftOf(scan) - FIRST_LINE),
    Option.getOrElse(() => ""),
  );

const unitColumn = (scan: Scan, line: number, column: number): number => {
  const offset = offsetOn(scan, line - shiftOf(scan));
  return unitsIn(lineText(scan, line), column - offset) + offset;
};

const inUnits =
  (scan: Scan) =>
  (found: Expected): Expected => {
    if (found.line === NOWHERE) {
      return found;
    }
    return {
      ...found,
      column: unitColumn(scan, found.line, found.column - FIRST_LINE) + FIRST_LINE,
      endColumn: unitColumn(scan, found.endLine, found.endColumn),
    };
  };

const sortedKeys = (found: readonly Expected[]): readonly string[] =>
  Arr.sort(pipe(found, Arr.map(keyOf)), Str.Order);

const pathOf = (scan: Scan): string => {
  if (Str.isEmpty(scan.path)) {
    return NO_PATH;
  }
  return scan.path;
};

/** @hime5 h56m.test.betterleaks-scans.test-directory */
const here = Effect.gen(function* here() {
  const path = yield* Path.Path;
  const file = yield* path.fromFileUrl(new URL(import.meta.url));
  return path.dirname(file);
});

/** @hime5 h56m.test.betterleaks-scans.recorded */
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

/** @hime5 h56m.test.betterleaks-scans.text */
const Text = Schema.String.pipe(Schema.withDecodingDefaultKey(Effect.succeed("")));

/** @hime5 h56m.test.betterleaks-scans.off-by-default */
const OffByDefault = Schema.Boolean.pipe(Schema.withDecodingDefaultKey(Effect.succeed(false)));

/** @hime5 h56m.test.betterleaks-scans.count */
const Count = Schema.Finite.pipe(Schema.withDecodingDefaultKey(Effect.succeed(NOWHERE)));

/** @hime5 h56m.test.betterleaks-scans.words */
const Words = Schema.Array(Schema.String).pipe(Schema.withDecodingDefaultKey(Effect.succeed([])));

/** @hime5 h56m.test.betterleaks-scans.component-schema */
const ComponentSchema = Schema.Struct({ id: Schema.String, within: Text, optional: OffByDefault });

/** @hime5 h56m.test.betterleaks-scans.components */
const Components = Schema.Array(ComponentSchema).pipe(
  Schema.withDecodingDefaultKey(Effect.succeed([])),
);

/** @hime5 h56m.test.betterleaks-scans.rule-schema */
const RuleSchema = Schema.Struct({
  id: Schema.String,
  description: Text,
  regex: Text,
  path: Text,
  keywords: Words,
  filter: Text,
  skipReport: OffByDefault,
  specificity: Count,
  valueGroup: Count,
  confidence: Text,
  components: Components,
});

/** @hime5 h56m.test.betterleaks-scans.rules */
const Rules = Schema.Array(RuleSchema).pipe(Schema.withDecodingDefaultKey(Effect.succeed([])));

/** @hime5 h56m.test.betterleaks-scans.config-schema */
const ConfigSchema = Schema.Struct({
  prefilter: Text,
  filter: Text,
  rules: Rules,
});

type Config = typeof ConfigSchema.Type;

const isConfidence = Schema.is(SecretSchema.fields.confidence);

const joinedFilter = (shared: string, own: string): string =>
  pipe(
    [shared, own],
    Arr.filter((filter) => Str.isNonEmpty(Str.trim(filter))),
    Arr.map((filter) => `(\n${filter}\n)`),
    Arr.join(" || "),
  );

const ruleWith =
  ({ prefilter, filter }: Config) =>
  ({ confidence, ...rule }: Config["rules"][number]): EngineRule => {
    const filtered = { ...rule, prefilter, filter: joinedFilter(filter, rule.filter) };
    if (isConfidence(confidence)) {
      return { ...filtered, confidence };
    }
    return filtered;
  };

const decodedConfigs = (
  configs: Readonly<Record<string, string>>,
): Effect.Effect<ReadonlyMap<string, Config>, Schema.SchemaError> =>
  Effect.forEach(
    Record.toEntries(configs),
    ([hash, text]) =>
      Schema.decodeEffect(ConfigSchema)(parse(text)).pipe(
        Effect.map((config) => [hash, config] as const),
      ),
    SEQUENTIAL,
  ).pipe(Effect.map((entries) => new Map(entries)));

const configOf = (configs: ReadonlyMap<string, Config>, scan: Scan): EngineConfig => {
  const config = Option.getOrElse(Option.fromNullishOr(configs.get(scan.config)), (): Config => ({
    prefilter: "",
    filter: "",
    rules: [],
  }));
  return {
    rules: pipe(config.rules, Arr.map(ruleWith(config))),
    maxDecodeDepth: scan.maxDecodeDepth,
  };
};

const detectorKey = (scan: Scan): string => `${scan.config} ${String(scan.maxDecodeDepth)}`;

const failureKeys = ({ message }: { readonly message: string }): readonly string[] => [
  `error: ${message}`,
];

const keysOf =
  (scan: Scan) =>
  (findings: readonly Secret[]): readonly string[] => {
    const expected = pipe(findings, Arr.map(expectedOf(scan)));
    return sortedKeys(expected);
  };

const wantOf = (scan: Scan): readonly string[] =>
  pipe(scan.expect, Arr.map(inUnits(scan)), sortedKeys);

const notRun = (scan: Scan): Outcome => ({
  id: scan.id,
  want: wantOf(scan),
  have: [`not run: ${Arr.join(scan.unsupported, ", ")}`],
});

const scanned =
  (detector: Detector) =>
  (scan: Scan): Effect.Effect<Outcome> =>
    detector.scanText({ path: pathOf(scan), text: scan.raw }).pipe(
      Effect.match({ onFailure: failureKeys, onSuccess: keysOf(scan) }),
      Effect.map((have) => ({ id: scan.id, want: wantOf(scan), have })),
    );

const outcomesOf =
  (files: ReadonlyMap<string, Config>) =>
  (group: Arr.NonEmptyReadonlyArray<Scan>): Effect.Effect<readonly Outcome[]> => {
    const first = Arr.headNonEmpty(group);
    return Effect.matchEffect(detectorOf(configOf(files, first)), {
      onFailure: (error) =>
        Effect.succeed(
          pipe(
            group,
            Arr.map((scan) => ({ id: scan.id, want: wantOf(scan), have: failureKeys(error) })),
          ),
        ),
      onSuccess: (detector) => Effect.forEach(group, scanned(detector), SEQUENTIAL),
    });
  };

const allOutcomes =
  (files: ReadonlyMap<string, Config>) =>
  (scans: readonly Scan[]): Effect.Effect<readonly Outcome[]> =>
    pipe(
      scans,
      Arr.filter((scan) => Arr.isReadonlyArrayEmpty(scan.unsupported)),
      Arr.groupBy(detectorKey),
      Record.values,
      (groups) => Effect.forEach(groups, outcomesOf(files), SEQUENTIAL),
      Effect.map((ran) => [
        ...pipe(
          scans,
          Arr.filter((scan) => Arr.isReadonlyArrayNonEmpty(scan.unsupported)),
          Arr.map(notRun),
        ),
        ...Arr.flatten(ran),
      ]),
    );

const usesAllowSignatures = ({ raw, unsupported }: Scan): boolean =>
  Arr.contains(unsupported, ALLOW_SIGNATURES.option) ||
  pipe(
    ALLOW_SIGNATURES.defaults,
    Arr.some((signature) => Str.includes(signature)(raw)),
  );

const differs = (outcome: Outcome): boolean =>
  !Arr.makeEquivalence(Str.Equivalence)(outcome.want, outcome.have);

const knownIds = (text: string): readonly string[] =>
  pipe(
    Str.split("\n")(text),
    Arr.map((line) => Str.trim(Arr.headNonEmpty(Str.split(" #")(line)))),
    Arr.filter(Str.isNonEmpty),
  );

/** @hime5 h56m.test.betterleaks-scans.verdict */
interface Verdict {
  readonly unexpected: readonly Outcome[];
  readonly fixed: readonly string[];
}

const verdictOf = (known: readonly string[], outcomes: readonly Outcome[]): Verdict => {
  const failingIds = pipe(
    outcomes,
    Arr.filter(differs),
    Arr.map((outcome) => outcome.id),
  );
  return {
    unexpected: pipe(
      outcomes,
      Arr.filter((outcome) => differs(outcome) && !Arr.contains(known, outcome.id)),
    ),
    fixed: pipe(
      known,
      Arr.filter((id) => !Arr.contains(failingIds, id)),
    ),
  };
};

/** @hime5 h56m.test.betterleaks-scans.matches-every-scan */
const matchesEveryScan = Effect.gen(function* matchesEveryScan() {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const dir = yield* here;
  const { configs, scans } = yield* recorded;
  const files = yield* decodedConfigs(configs);
  const compared = pipe(scans, Arr.filter(Predicate.not(usesAllowSignatures)));
  const outcomes = yield* allOutcomes(files)(compared);
  const known = yield* fileSystem.readFileString(path.join(dir, KNOWN));

  expect(verdictOf(knownIds(known), outcomes)).toStrictEqual({ unexpected: [], fixed: [] });
});

layer(nodeServicesLayer)("Betterleaks engine scans", (it) => {
  it.effect("finds what Betterleaks finds in the scans of its own tests", () =>
    Effect.scoped(matchesEveryScan),
  );
});
