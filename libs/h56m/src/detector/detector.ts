import { Array as Arr, Effect, Record as Rec, Schema, Struct, pipe } from "effect";

import { H56mError } from "#/errors.ts";
import { askNative, callNative } from "#/native.ts";
import type {
  EngineConfig,
  FilesInput,
  NativeChanges,
  NativeDetector,
  TextInput,
} from "#/native.ts";
import type { Plugin } from "#/settings.ts";

import { engineRulesOf } from "./engine.ts";
import type { Chosen } from "./engine.ts";
import { FindingSchema } from "./finding.ts";
import type { Finding } from "./finding.ts";

/** @hime5 h56m.detector.one-file */
const ONE_FILE = 1;

/** @hime5 h56m.detector.findings-schema */
const FindingsSchema = Schema.Array(FindingSchema);

/** @hime5 h56m.detector.changes-scan */
interface ChangesScan {
  readonly changes: NativeChanges;
  readonly paths: readonly string[];
}

/** @hime5 h56m.detector.text-detector */
interface TextDetector {
  readonly scanText: (scan: TextInput) => Effect.Effect<readonly Finding[], H56mError>;
}

/** @hime5 h56m.detector.detector */
export interface Detector extends TextDetector {
  readonly scanFiles: (scan: FilesInput) => Effect.Effect<readonly Finding[], H56mError>;
  readonly scanChanges: (scan: ChangesScan) => Effect.Effect<readonly Finding[], H56mError>;
}

const scannerOf = (detector: NativeDetector): Detector => ({
  scanText: (scan) =>
    askNative({
      name: "h56m.text",
      files: ONE_FILE,
      call: () => detector.scan(scan),
      answer: FindingsSchema,
    }).pipe(Effect.withSpan("h56m.scan_text")),
  scanFiles: (scan) =>
    askNative({
      name: "h56m.files",
      files: Arr.length(scan.paths),
      call: () => detector.scanFiles(scan),
      answer: FindingsSchema,
    }).pipe(Effect.withSpan("h56m.scan_files")),
  scanChanges: ({ changes, paths }) =>
    askNative({
      name: "h56m.changes",
      files: Arr.length(paths),
      call: () => detector.scanChanges(changes, { paths }),
      answer: FindingsSchema,
    }).pipe(Effect.withSpan("h56m.scan_changes")),
});

export const detectorOf = ({
  ignoredSecrets = [],
  ...config
}: EngineConfig): Effect.Effect<Detector, H56mError> =>
  callNative({
    name: "h56m",
    call: (addon) => new addon.SecretDetector({ config, ignored: ignoredSecrets }),
  }).pipe(Effect.map(scannerOf));

/** @hime5 h56m.detector.detector-config */
interface DetectorConfig {
  readonly rules: readonly Chosen[];
  readonly filter?: string;
  readonly ignoredSecrets?: readonly string[];
  readonly maxDecodeDepth?: number;
}

/** @internal */
export const detectorFor = ({
  rules,
  ...rest
}: DetectorConfig): Effect.Effect<Detector, H56mError> =>
  detectorOf({ ...rest, rules: engineRulesOf(rules) });

export const makeDetector = (config: DetectorConfig): Effect.Effect<TextDetector, H56mError> =>
  Arr.match(config.rules, {
    onEmpty: () => Effect.fail(H56mError.make({ message: "h56m: 有効なルールが 0 個" })),
    onNonEmpty: () => detectorFor(config).pipe(Effect.map(Struct.pick(["scanText"]))),
  });

export const chosenIn = (name: string, plugin: Plugin): readonly Chosen[] =>
  pipe(
    Rec.toEntries(plugin.rules),
    Arr.map(([id, rule]): Chosen => ({ id: `${name}/${id}`, rule })),
  );
