import { callAddon, exposes, loadAddon } from "@r_masseater/vpa-lintframe/addon";
import { Effect, Schema } from "effect";

import { failedWith } from "#/errors.ts";
import type { H56mError } from "#/errors.ts";

/** @hime5 h56m.native.engine-component */
export interface EngineComponent {
  readonly id: string;
  readonly within: string;
  readonly optional: boolean;
}

/** @hime5 h56m.native.engine-rule */
export interface EngineRule {
  readonly id: string;
  readonly description: string;
  readonly regex: string;
  readonly path: string;
  readonly keywords: readonly string[];
  readonly prefilter?: string;
  readonly filter: string;
  readonly skipReport: boolean;
  readonly specificity: number;
  readonly valueGroup: number;
  readonly confidence: string;
  readonly components: readonly EngineComponent[];
}

/** @hime5 h56m.native.engine-config */
export interface EngineConfig {
  readonly rules: readonly EngineRule[];
  readonly prefilter?: string;
  readonly filter?: string;
  readonly maxDecodeDepth?: number;
  readonly ignoredSecrets?: readonly string[];
}

/** @hime5 h56m.native.detector-input */
interface DetectorInput {
  readonly config: Omit<EngineConfig, "ignoredSecrets">;
  readonly ignored: readonly string[];
}

/** @hime5 h56m.native.text-input */
export interface TextInput {
  readonly path: string;
  readonly text: string;
}

/** @hime5 h56m.native.files-input */
export interface FilesInput {
  readonly root: string;
  readonly paths: readonly string[];
}

/** @hime5 h56m.native.git-input */
interface GitInput {
  readonly root: string;
  readonly source: unknown;
}

/** @hime5 h56m.native.paths-input */
interface PathsInput {
  readonly paths: readonly string[];
}

/** @hime5 h56m.native.native-changes */
export interface NativeChanges {
  readonly paths: () => readonly string[];
  readonly commits: () => number | null;
  readonly texts: (input: PathsInput) => unknown;
  readonly messages: () => unknown;
}

/** @hime5 h56m.native.native-detector */
export interface NativeDetector {
  readonly scan: (input: TextInput) => unknown;
  readonly scanFiles: (input: FilesInput) => unknown;
  readonly scanChanges: (from: NativeChanges, input: PathsInput) => unknown;
}

/** @hime5 h56m.native.native */
interface Native {
  readonly SecretDetector: new (input: DetectorInput) => NativeDetector;
  readonly GitChanges: new (input: GitInput) => NativeChanges;
  readonly startSpans: () => void;
  readonly takeSpans: () => string;
}

const isNative = exposes<Native>(["SecretDetector", "GitChanges", "startSpans", "takeSpans"]);

/** @hime5 h56m.native.addon */
const native: Effect.Effect<Native, H56mError> = loadAddon({
  packageName: "@r_masseater/h56m",
  binary: "h56m",
  from: import.meta.url,
  isAddon: isNative,
  failWith: failedWith,
});

/** @hime5 h56m.native.whole-repository */
const WHOLE_REPOSITORY = 0;

interface Call<Answer> {
  readonly name: string;
  readonly files?: number;
  readonly call: (addon: Native) => Answer;
}

export const callNative = <Answer>({
  name,
  files = WHOLE_REPOSITORY,
  call,
}: Call<Answer>): Effect.Effect<Answer, H56mError> =>
  callAddon({ addon: native, name, files, call, failWith: failedWith });

interface Question<Answer> extends Call<unknown> {
  readonly answer: Schema.Decoder<Answer>;
}

export const askNative = <Answer>({
  answer,
  ...call
}: Question<Answer>): Effect.Effect<Answer, H56mError> =>
  callNative(call).pipe(
    Effect.flatMap((answered) =>
      Schema.decodeUnknownEffect(answer)(answered).pipe(
        Effect.mapError(failedWith("h56m returned an unknown shape")),
      ),
    ),
  );
