import { callAddon, traceparent } from "@r_masseater/lint-host";
import { Effect, Option, Schema } from "effect";

import { FindingSchema } from "#/config/index.ts";
import type { DetectorConfig, Finding, GitSource, H56mConfig } from "#/config/index.ts";
import { failedWith } from "#/errors.ts";
import type { H56mError } from "#/errors.ts";
import { native } from "#/native/index.ts";
import type { NativeDetector } from "#/native/index.ts";

/**
 * Files a text scan covers, recorded on its span.
 * @hime5 h56m.detector.one-file
 */
const ONE_FILE = 1;

/**
 * Stands for a scan that covers the whole repository rather than a count of files.
 * @hime5 h56m.detector.whole-repository
 */
const WHOLE_REPOSITORY = 0;

/** Reads the findings the native scanner returns. */
const decodeFindings = Schema.decodeUnknownEffect(Schema.Array(FindingSchema));

/** A text to scan for secrets, with the path it is reported under. */
export interface TextScan {
  readonly path: string;
  readonly text: string;
}

/** A repository to scan for secrets and which commits or changes to read. */
export interface GitScan {
  readonly root: string;
  readonly source: GitSource;
}

/** Scans text or git history for leaked secrets. */
export interface Detector {
  readonly scanText: (scan: TextScan) => Effect.Effect<readonly Finding[], H56mError>;
  readonly scanGit: (scan: GitScan) => Effect.Effect<readonly Finding[], H56mError>;
}

/** A native call input, with the trace context when one is active. */
type Traced<Input> = Input | (Input & { readonly traceparent: string });

/** Adds the current trace context to a native call, so its spans join the caller's trace. */
const withParent = <Input extends object>(input: Input): Effect.Effect<Traced<Input>> =>
  traceparent.pipe(
    Effect.map(
      Option.match({
        onNone: (): Traced<Input> => input,
        onSome: (value): Traced<Input> => ({ ...input, traceparent: value }),
      }),
    ),
  );

/** One call into the native scanner, named for its span. */
interface NativeScan {
  readonly name: string;
  readonly files: number;
  readonly call: () => unknown;
}

/** Calls the native scanner and reads the findings it returns. */
const run = ({ name, files, call }: NativeScan): Effect.Effect<readonly Finding[], H56mError> =>
  callAddon({ addon: native, name, files, call, failWith: failedWith }).pipe(
    Effect.flatMap((found) =>
      decodeFindings(found).pipe(Effect.mapError(failedWith("h56m returned an unknown shape"))),
    ),
  );

/** Wraps a native detector in traced Effect calls. */
const scannerOf = (detector: NativeDetector): Detector => ({
  scanText: (scan) =>
    withParent(scan).pipe(
      Effect.flatMap((input) =>
        run({ name: "h56m.text", files: ONE_FILE, call: () => detector.scan(input) }),
      ),
      Effect.withSpan("h56m.scan_text"),
    ),
  scanGit: (scan) =>
    withParent(scan).pipe(
      Effect.flatMap((input) =>
        run({ name: "h56m.git", files: WHOLE_REPOSITORY, call: () => detector.scanGit(input) }),
      ),
      Effect.withSpan("h56m.scan_git", { attributes: { "h56m.source": scan.source.type } }),
    ),
});

/** Builds a secret detector from its settings and the secrets to ignore. */
export const detectorOf = Effect.fn("h56m.detector")(function* detectorOf(config: DetectorConfig) {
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

/** Builds a secret detector, with the default rules when no settings are given. */
export const makeDetector = (config: H56mConfig = {}): ReturnType<typeof detectorOf> =>
  detectorOf(config);
