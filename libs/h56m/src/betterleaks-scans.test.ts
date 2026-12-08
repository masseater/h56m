import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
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

import type { Finding } from "#/config/index.ts";
import type { H56mError } from "#/errors.ts";

import { detectorOf } from "./detector.ts";

/** @hime5 h56m.test.betterleaks-scans.fixture Gzipped recording of every scan Betterleaks runs in its own tests, with the findings it expects. */
const FIXTURE = "fixtures/betterleaks-scans.json.gz";

/** @hime5 h56m.test.betterleaks-scans.known-failures File listing the recorded scans that are allowed to differ from Betterleaks for now, so new regressions still fail. */
const KNOWN = "fixtures/betterleaks-scans-known-failures.txt";

/** @hime5 h56m.test.betterleaks-scans.no-path File name given to a scan recorded without one, since the detector needs a path for each text. */
const NO_PATH = "input";

/** @hime5 h56m.test.betterleaks-scans.first-line Number of the first line, since findings count lines from one. */
const FIRST_LINE = 1;

/** @hime5 h56m.test.betterleaks-scans.nowhere Position recorded for a finding that matched only the file path and has no place in the text. */
const NOWHERE = 0;

/** @hime5 h56m.test.betterleaks-scans.timeout Twenty minutes, enough for the replay of every recorded scan to finish. */
const TIMEOUT = 1_200_000;

/** @hime5 h56m.test.betterleaks-scans.sequential Runs the scans one at a time so the detectors do not compete for memory. */
const SEQUENTIAL = { concurrency: 1 } as const;

const ExpectedSchema = Schema.Struct({
  rule: Schema.String,
  secret: Schema.String,
  line: Schema.Int,
  column: Schema.Int,
  endLine: Schema.Int,
  endColumn: Schema.Int,
});

type Expected = typeof ExpectedSchema.Type;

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

const Recorded = Schema.fromJsonString(
  Schema.Struct({
    configs: Schema.Record(Schema.String, Schema.String),
    scans: Schema.Array(ScanSchema),
  }),
);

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

const isPathOnly = (found: Finding): boolean =>
  Str.isEmpty(found.secret) && found.line === FIRST_LINE && found.endColumn === NOWHERE;

const shiftOf = (scan: Scan): number => Math.max(scan.startLine, FIRST_LINE) - FIRST_LINE;

const offsetOn = (scan: Scan, line: number): number =>
  Number(line === FIRST_LINE) * scan.columnOffset;

const expectedOf =
  (scan: Scan) =>
  (found: Finding): Expected => {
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
      secret: found.secret,
      line: found.line + shiftOf(scan),
      column: found.column + offsetOn(scan, found.line),
      endLine: found.endLine + shiftOf(scan),
      endColumn: found.endColumn + offsetOn(scan, found.endLine),
    };
  };

/** @hime5 h56m.test.betterleaks-scans.encoder Shared UTF-8 encoder used to count bytes of a line when converting Betterleaks byte columns. */
const ENCODER = new TextEncoder();

/** @hime5 h56m.test.betterleaks-scans.decoder Shared UTF-8 decoder that turns a byte prefix back into text to count its UTF-16 units. */
const DECODER = new TextDecoder();

/** @hime5 h56m.test.betterleaks-scans.coerced Replacement character that stands for an invalid byte in the recorded text. */
const COERCED = "\uFFFD";

/** @hime5 h56m.test.betterleaks-scans.one-byte Single-byte stand-in for a replacement character, since Betterleaks counted the original invalid byte as one byte. */
const ONE_BYTE = "?";

/** @hime5 h56m.test.betterleaks-scans.line-start Byte index where a line begins when slicing a prefix of it. */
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

/** @hime5 h56m.test.betterleaks-scans.test-directory Directory of the test file, where the fixtures are found. */
const here = Effect.gen(function* here() {
  const path = yield* Path.Path;
  const file = yield* path.fromFileUrl(new URL(import.meta.url));
  return path.dirname(file);
});

/** @hime5 h56m.test.betterleaks-scans.recorded Reads and unzips the fixture and decodes the recorded configs and scans. */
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

const writtenConfigs = Effect.fn("writtenConfigs")(function* writtenConfigs(
  configs: Readonly<Record<string, string>>,
) {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const dir = yield* fileSystem.makeTempDirectoryScoped();
  const written = yield* Effect.forEach(
    Record.toEntries(configs),
    ([hash, text]) => {
      const file = path.join(dir, `${hash}.toml`);
      return Effect.as(fileSystem.writeFileString(file, text), [hash, file] as const);
    },
    SEQUENTIAL,
  );
  return new Map(written);
});

const configPath = (files: ReadonlyMap<string, string>, scan: Scan): string =>
  Option.getOrElse(Option.fromNullishOr(files.get(scan.config)), () => "");

const found =
  (files: ReadonlyMap<string, string>) =>
  (scan: Scan): Effect.Effect<readonly Finding[], H56mError> =>
    detectorOf({
      extend: { path: configPath(files, scan) },
      maxDecodeDepth: scan.maxDecodeDepth,
    }).pipe(
      Effect.flatMap((detector) => detector.scanText({ path: pathOf(scan), text: scan.raw })),
    );

const failureKeys = ({ message }: { readonly message: string }): readonly string[] => [
  `error: ${message}`,
];

const keysOf =
  (scan: Scan) =>
  (findings: readonly Finding[]): readonly string[] => {
    const expected = pipe(findings, Arr.map(expectedOf(scan)));
    return sortedKeys(expected);
  };

const scanned =
  (files: ReadonlyMap<string, string>) =>
  (scan: Scan): Effect.Effect<readonly string[]> =>
    Effect.match(found(files)(scan), { onFailure: failureKeys, onSuccess: keysOf(scan) });

const outcomeOf =
  (files: ReadonlyMap<string, string>) =>
  (scan: Scan): Effect.Effect<Outcome> => {
    const converted = pipe(scan.expect, Arr.map(inUnits(scan)));
    const want = sortedKeys(converted);
    if (Arr.isReadonlyArrayNonEmpty(scan.unsupported)) {
      return Effect.succeed({
        id: scan.id,
        want,
        have: [`not run: ${Arr.join(scan.unsupported, ", ")}`],
      });
    }
    return Effect.map(scanned(files)(scan), (have) => ({ id: scan.id, want, have }));
  };

const differs = (outcome: Outcome): boolean =>
  !Arr.makeEquivalence(Str.Equivalence)(outcome.want, outcome.have);

const knownIds = (text: string): readonly string[] =>
  pipe(
    Str.split("\n")(text),
    Arr.map((line) => Str.trim(Arr.headNonEmpty(Str.split(" #")(line)))),
    Arr.filter(Str.isNonEmpty),
  );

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

/** @hime5 h56m.test.betterleaks-scans.matches-every-scan Replays every recorded Betterleaks scan and expects no new failure and no stale known failure. */
const matchesEveryScan = Effect.gen(function* matchesEveryScan() {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const dir = yield* here;
  const { configs, scans } = yield* recorded;
  const files = yield* writtenConfigs(configs);
  const outcomes = yield* Effect.forEach(scans, outcomeOf(files), SEQUENTIAL);
  const known = yield* fileSystem.readFileString(path.join(dir, KNOWN));

  expect(verdictOf(knownIds(known), outcomes)).toStrictEqual({ unexpected: [], fixed: [] });
});

layer(nodeServicesLayer)("Betterleaks engine scans", (it) => {
  it.effect(
    "finds what Betterleaks finds in every scan of its own tests",
    () => Effect.scoped(matchesEveryScan),
    TIMEOUT,
  );
});
