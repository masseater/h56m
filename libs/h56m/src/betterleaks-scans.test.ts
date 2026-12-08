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

/**
 * Gzipped recording of every scan Betterleaks runs in its own tests, with the findings it expects.
 * @hime5 h56m.test.betterleaks-scans.fixture
 */
const FIXTURE = "fixtures/betterleaks-scans.json.gz";

/**
 * File listing the recorded scans that are allowed to differ from Betterleaks for now, so new
 * regressions still fail.
 * @hime5 h56m.test.betterleaks-scans.known-failures
 */
const KNOWN = "fixtures/betterleaks-scans-known-failures.txt";

/**
 * File name given to a scan recorded without one, since the detector needs a path for each text.
 * @hime5 h56m.test.betterleaks-scans.no-path
 */
const NO_PATH = "input";

/**
 * Number of the first line, since findings count lines from one.
 * @hime5 h56m.test.betterleaks-scans.first-line
 */
const FIRST_LINE = 1;

/**
 * Position recorded for a finding that matched only the file path and has no place in the text.
 * @hime5 h56m.test.betterleaks-scans.nowhere
 */
const NOWHERE = 0;

/**
 * Twenty minutes, enough for the replay of every recorded scan to finish.
 * @hime5 h56m.test.betterleaks-scans.timeout
 */
const TIMEOUT = 1_200_000;

/**
 * Runs the scans one at a time so the detectors do not compete for memory.
 * @hime5 h56m.test.betterleaks-scans.sequential
 */
const SEQUENTIAL = { concurrency: 1 } as const;

/** Shape of a finding Betterleaks expects: the rule, the secret and its start and end positions. */
const ExpectedSchema = Schema.Struct({
  rule: Schema.String,
  secret: Schema.String,
  line: Schema.Int,
  column: Schema.Int,
  endLine: Schema.Int,
  endColumn: Schema.Int,
});

/** Finding in the form Betterleaks records, used for both the wanted and the actual side. */
type Expected = typeof ExpectedSchema.Type;

/**
 * Shape of one recorded scan: its config, decode depth, unsupported features, input text, path,
 * position shift and expected findings.
 */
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

/** One Betterleaks test scan replayed against the h56m detector. */
type Scan = typeof ScanSchema.Type;

/** Decoder of the fixture JSON, holding the configs by hash and the scans that use them. */
const Recorded = Schema.fromJsonString(
  Schema.Struct({
    configs: Schema.Record(Schema.String, Schema.String),
    scans: Schema.Array(ScanSchema),
  }),
);

/** Wanted and actual finding keys of one scan, compared to decide whether it matches. */
interface Outcome {
  readonly id: string;
  readonly want: readonly string[];
  readonly have: readonly string[];
}

/** Comparable text of a finding, reduced to the rule alone when it matched only the path. */
const keyOf = (found: Expected): string => {
  if (Str.isEmpty(found.secret) && found.line === NOWHERE) {
    return `${found.rule}|`;
  }
  return `${found.rule}|${found.secret}|${String(found.line)}:${String(found.column)}-${String(found.endLine)}:${String(found.endColumn)}`;
};

/** Recognizes an h56m finding that matched the path rather than text in the file. */
const isPathOnly = (found: Finding): boolean =>
  Str.isEmpty(found.secret) && found.line === FIRST_LINE && found.endColumn === NOWHERE;

/** Lines to add to a finding because the recorded scan started below the first line. */
const shiftOf = (scan: Scan): number => Math.max(scan.startLine, FIRST_LINE) - FIRST_LINE;

/** Columns to add on the first line, where the recorded scan began part way along it. */
const offsetOn = (scan: Scan, line: number): number =>
  Number(line === FIRST_LINE) * scan.columnOffset;

/** Converts an h56m finding to the positions Betterleaks would report for the same scan. */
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

/**
 * Shared UTF-8 encoder used to count bytes of a line when converting Betterleaks byte columns.
 * @hime5 h56m.test.betterleaks-scans.encoder
 */
const ENCODER = new TextEncoder();

/**
 * Shared UTF-8 decoder that turns a byte prefix back into text to count its UTF-16 units.
 * @hime5 h56m.test.betterleaks-scans.decoder
 */
const DECODER = new TextDecoder();

/**
 * Replacement character that stands for an invalid byte in the recorded text.
 * @hime5 h56m.test.betterleaks-scans.coerced
 */
const COERCED = "\uFFFD";

/**
 * Single-byte stand-in for a replacement character, since Betterleaks counted the original invalid
 * byte as one byte.
 * @hime5 h56m.test.betterleaks-scans.one-byte
 */
const ONE_BYTE = "?";

/**
 * Byte index where a line begins when slicing a prefix of it.
 * @hime5 h56m.test.betterleaks-scans.line-start
 */
const LINE_START = 0;

/**
 * Counts the UTF-16 units in the first bytes of a line, converting a Go byte column to a JavaScript
 * one.
 */
const unitsIn = (text: string, bytes: number): number => {
  const encoded = ENCODER.encode(Str.replaceAll(COERCED, ONE_BYTE)(text));
  return DECODER.decode(encoded.slice(LINE_START, bytes)).length;
};

/** Text of a line of the recorded input, by the line number the finding reports. */
const lineText = (scan: Scan, line: number): string =>
  pipe(
    Str.split("\n")(scan.raw),
    Arr.get(line - shiftOf(scan) - FIRST_LINE),
    Option.getOrElse(() => ""),
  );

/** Converts a byte column on a line to UTF-16 units, keeping the first-line offset as it is. */
const unitColumn = (scan: Scan, line: number, column: number): number => {
  const offset = offsetOn(scan, line - shiftOf(scan));
  return unitsIn(lineText(scan, line), column - offset) + offset;
};

/** Converts the columns Betterleaks expects from bytes to the UTF-16 units h56m reports. */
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

/** Sorted comparable texts of findings, so order does not affect a match. */
const sortedKeys = (found: readonly Expected[]): readonly string[] =>
  Arr.sort(pipe(found, Arr.map(keyOf)), Str.Order);

/** Path the scan's text is given under, falling back to a placeholder when none was recorded. */
const pathOf = (scan: Scan): string => {
  if (Str.isEmpty(scan.path)) {
    return NO_PATH;
  }
  return scan.path;
};

/**
 * Directory of the test file, where the fixtures are found.
 * @hime5 h56m.test.betterleaks-scans.test-directory
 */
const here = Effect.gen(function* here() {
  const path = yield* Path.Path;
  const file = yield* path.fromFileUrl(new URL(import.meta.url));
  return path.dirname(file);
});

/**
 * Reads and unzips the fixture and decodes the recorded configs and scans.
 * @hime5 h56m.test.betterleaks-scans.recorded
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
 * Writes each recorded Betterleaks config to a scoped temporary file and maps its hash to that
 * path.
 */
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

/** Temporary file holding the config a scan uses. */
const configPath = (files: ReadonlyMap<string, string>, scan: Scan): string =>
  Option.getOrElse(Option.fromNullishOr(files.get(scan.config)), () => "");

/** Runs the h56m detector built from the scan's config and decode depth on the recorded text. */
const found =
  (files: ReadonlyMap<string, string>) =>
  (scan: Scan): Effect.Effect<readonly Finding[], H56mError> =>
    detectorOf({
      extend: { path: configPath(files, scan) },
      maxDecodeDepth: scan.maxDecodeDepth,
    }).pipe(
      Effect.flatMap((detector) => detector.scanText({ path: pathOf(scan), text: scan.raw })),
    );

/**
 * Records a detector failure as a key, so it shows up as a mismatch rather than stopping the run.
 */
const failureKeys = ({ message }: { readonly message: string }): readonly string[] => [
  `error: ${message}`,
];

/** Comparable keys of the findings h56m reported, in Betterleaks positions. */
const keysOf =
  (scan: Scan) =>
  (findings: readonly Finding[]): readonly string[] => {
    const expected = pipe(findings, Arr.map(expectedOf(scan)));
    return sortedKeys(expected);
  };

/** Actual finding keys of one scan, including a failure key when the detector failed. */
const scanned =
  (files: ReadonlyMap<string, string>) =>
  (scan: Scan): Effect.Effect<readonly string[]> =>
    Effect.match(found(files)(scan), { onFailure: failureKeys, onSuccess: keysOf(scan) });

/** Wanted and actual keys of one scan, marking scans that need unsupported features as not run. */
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

/** Tells whether a scan's actual findings differ from what Betterleaks expects. */
const differs = (outcome: Outcome): boolean =>
  !Arr.makeEquivalence(Str.Equivalence)(outcome.want, outcome.have);

/** Scan ids listed in the known failures file, with comments after " #" removed. */
const knownIds = (text: string): readonly string[] =>
  pipe(
    Str.split("\n")(text),
    Arr.map((line) => Str.trim(Arr.headNonEmpty(Str.split(" #")(line)))),
    Arr.filter(Str.isNonEmpty),
  );

/**
 * Scans that fail without being known, and known failures that now pass and should leave the list.
 */
interface Verdict {
  readonly unexpected: readonly Outcome[];
  readonly fixed: readonly string[];
}

/** Compares outcomes with the known failures to find new failures and fixed scans. */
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

/**
 * Replays every recorded Betterleaks scan and expects no new failure and no stale known failure.
 * @hime5 h56m.test.betterleaks-scans.matches-every-scan
 */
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
