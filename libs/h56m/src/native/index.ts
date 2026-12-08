import { loadAddon } from "@r_masseater/lint-host";
import { Predicate } from "effect";
import type { Effect } from "effect";

import type { DetectorConfig } from "#/config/index.ts";
import { failedWith } from "#/errors.ts";
import type { H56mError } from "#/errors.ts";

/** What the native scanner is built from. */
export interface DetectorInput {
  readonly config: Omit<DetectorConfig, "ignoredSecrets">;
  readonly ignored: readonly string[];
  readonly traceparent?: string;
}

/** A text the native scanner reads. */
export interface TextInput {
  readonly path: string;
  readonly text: string;
  readonly traceparent?: string;
}

/** A repository the native scanner reads. */
export interface GitInput {
  readonly root: string;
  readonly source: unknown;
  readonly traceparent?: string;
}

/** The scanner the native addon builds. */
export interface NativeDetector {
  readonly scan: (input: TextInput) => unknown;
  readonly scanGit: (input: GitInput) => unknown;
}

/** What the native addon exports. */
export interface Native {
  readonly SecretDetector: new (input: DetectorInput) => NativeDetector;
  readonly flushTelemetry: () => Promise<void>;
}

/** Tells whether a loaded module is the h56m native addon. */
const isNative = (value: unknown): value is Native =>
  Predicate.hasProperty(value, "SecretDetector") &&
  Predicate.isFunction(value.SecretDetector) &&
  Predicate.hasProperty(value, "flushTelemetry") &&
  Predicate.isFunction(value.flushTelemetry);

/**
 * The native addon that scans for secrets, loaded for this platform.
 * @hime5 h56m.native.addon
 */
export const native: Effect.Effect<Native, H56mError> = loadAddon({
  packageName: "@r_masseater/h56m",
  binary: "h56m",
  from: import.meta.url,
  isAddon: isNative,
  failWith: failedWith,
});
