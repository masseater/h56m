import { exposes, loadAddon } from "@r_masseater/vpa-lintframe/addon";
import type { Effect } from "effect";

import type { EngineConfig } from "#/engine.ts";
import { failedWith } from "#/errors.ts";
import type { H56mError } from "#/errors.ts";

/** @hime5 h56m.native.detector-input */
export interface DetectorInput {
  readonly config: Omit<EngineConfig, "ignoredSecrets">;
  readonly ignored: readonly string[];
  readonly traceparent?: string;
}

/** @hime5 h56m.native.text-input */
export interface TextInput {
  readonly path: string;
  readonly text: string;
  readonly traceparent?: string;
}

/** @hime5 h56m.native.files-input */
export interface FilesInput {
  readonly root: string;
  readonly paths: readonly string[];
  readonly traceparent?: string;
}

/** @hime5 h56m.native.git-input */
export interface GitInput {
  readonly root: string;
  readonly source: unknown;
  readonly traceparent?: string;
}

/** @hime5 h56m.native.paths-input */
export interface PathsInput {
  readonly paths: readonly string[];
  readonly traceparent?: string;
}

/** @hime5 h56m.native.messages-input */
export interface MessagesInput {
  readonly traceparent?: string;
}

/** @hime5 h56m.native.native-changes */
export interface NativeChanges {
  readonly paths: () => readonly string[];
  readonly commits: () => number | null;
  readonly texts: (input: PathsInput) => unknown;
  readonly messages: (input: MessagesInput) => unknown;
}

/** @hime5 h56m.native.native-detector */
export interface NativeDetector {
  readonly scan: (input: TextInput) => unknown;
  readonly scanFiles: (input: FilesInput) => unknown;
  readonly scanChanges: (from: NativeChanges, input: PathsInput) => unknown;
  readonly scanGit: (input: GitInput) => unknown;
}

/** @hime5 h56m.native.native */
export interface Native {
  readonly SecretDetector: new (input: DetectorInput) => NativeDetector;
  readonly GitChanges: new (input: GitInput) => NativeChanges;
  readonly flushTelemetry: () => Promise<void>;
}

const isNative = exposes<Native>(["SecretDetector", "GitChanges", "flushTelemetry"]);

/** @hime5 h56m.native.addon */
export const native: Effect.Effect<Native, H56mError> = loadAddon({
  packageName: "@r_masseater/h56m",
  binary: "h56m",
  from: import.meta.url,
  isAddon: isNative,
  failWith: failedWith,
});
