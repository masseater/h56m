import { callAddon } from "@r_masseater/vpa-lintframe/addon";
import { Array as Arr, Effect, Record as Rec, Schema, Struct, pipe } from "effect";

import { engineRulesOf } from "#/engine.ts";
import type { Chosen, EngineConfig } from "#/engine.ts";
import { H56mError, failedWith } from "#/errors.ts";
import { FindingSchema } from "#/finding.ts";
import type { Finding } from "#/finding.ts";
import { native } from "#/native.ts";
import type { NativeChanges, NativeDetector } from "#/native.ts";
import type { Plugin } from "#/settings.ts";
import { withParent } from "#/traced.ts";

/** @hime5 h56m.detector.one-file */
const ONE_FILE = 1;

/** @hime5 h56m.detector.whole-repository */
const WHOLE_REPOSITORY = 0;

const decodeFindings = Schema.decodeUnknownEffect(Schema.Array(FindingSchema));

/** @hime5 h56m.detector.text-scan */
interface TextScan {
  readonly path: string;
  readonly text: string;
}

/** @hime5 h56m.detector.files-scan */
interface FilesScan {
  readonly root: string;
  readonly paths: readonly string[];
}

/** @hime5 h56m.detector.changes-scan */
interface ChangesScan {
  readonly changes: NativeChanges;
  readonly paths: readonly string[];
}

/** @hime5 h56m.detector.text-detector */
interface TextDetector {
  readonly scanText: (scan: TextScan) => Effect.Effect<readonly Finding[], H56mError>;
}

/** @hime5 h56m.detector.detector */
export interface Detector extends TextDetector {
  readonly scanFiles: (scan: FilesScan) => Effect.Effect<readonly Finding[], H56mError>;
  readonly scanChanges: (scan: ChangesScan) => Effect.Effect<readonly Finding[], H56mError>;
}

/** @hime5 h56m.detector.native-scan */
interface NativeScan {
  readonly name: string;
  readonly files: number;
  readonly call: () => unknown;
}

const run = ({ name, files, call }: NativeScan): Effect.Effect<readonly Finding[], H56mError> =>
  callAddon({ addon: native, name, files, call, failWith: failedWith }).pipe(
    Effect.flatMap((found) =>
      decodeFindings(found).pipe(Effect.mapError(failedWith("h56m returned an unknown shape"))),
    ),
  );

const scannerOf = (detector: NativeDetector): Detector => ({
  scanText: (scan) =>
    withParent(scan).pipe(
      Effect.flatMap((input) =>
        run({ name: "h56m.text", files: ONE_FILE, call: () => detector.scan(input) }),
      ),
      Effect.withSpan("h56m.scan_text"),
    ),
  scanFiles: (scan) =>
    withParent(scan).pipe(
      Effect.flatMap((input) =>
        run({
          name: "h56m.files",
          files: Arr.length(scan.paths),
          call: () => detector.scanFiles(input),
        }),
      ),
      Effect.withSpan("h56m.scan_files"),
    ),
  scanChanges: ({ changes, paths }) =>
    withParent({ paths }).pipe(
      Effect.flatMap((input) =>
        run({
          name: "h56m.changes",
          files: Arr.length(paths),
          call: () => detector.scanChanges(changes, input),
        }),
      ),
      Effect.withSpan("h56m.scan_changes"),
    ),
});

export const detectorOf = Effect.fn(function* detectorOf(config: EngineConfig) {
  const { ignoredSecrets = [], ...rest } = config;
  const input = yield* withParent({ config: rest, ignored: ignoredSecrets });
  const detector = yield* callAddon({
    addon: native,
    name: "h56m",
    files: WHOLE_REPOSITORY,
    call: (addon) => new addon.SecretDetector(input),
    failWith: failedWith,
  });
  return scannerOf(detector);
});

/** @hime5 h56m.detector.detector-config */
interface DetectorConfig {
  readonly rules: readonly Chosen[];
  readonly filter?: string;
  readonly ignoredSecrets?: readonly string[];
  readonly maxDecodeDepth?: number;
}

export const makeDetector = ({
  rules,
  ...rest
}: DetectorConfig): Effect.Effect<TextDetector, H56mError> =>
  Arr.match(rules, {
    onEmpty: () => Effect.fail(H56mError.make({ message: "h56m: 有効なルールが 0 個" })),
    onNonEmpty: (chosen) =>
      detectorOf({ ...rest, rules: engineRulesOf(chosen) }).pipe(
        Effect.map(Struct.pick(["scanText"])),
      ),
  });

export const chosenIn = (name: string, plugin: Plugin): readonly Chosen[] =>
  pipe(
    Rec.toEntries(plugin.rules),
    Arr.map(([id, rule]): Chosen => ({ id: `${name}/${id}`, rule })),
  );
