import { checkNative } from "@r_masseater/vpa-lintframe/addon";
import { Array as Arr, Effect, FileSystem, Path } from "effect";
import type { PlatformError } from "effect";

import { lintAt } from "./lint.ts";
import type { Lint } from "./lint.ts";
import type { Place } from "./place.ts";

/** @hime5 h56m.files.read-file */
interface ReadFile {
  readonly path: string;
  readonly text: string;
}

const isRegularFile = (
  file: string,
): Effect.Effect<boolean, PlatformError.PlatformError, FileSystem.FileSystem> =>
  FileSystem.FileSystem.pipe(
    Effect.flatMap((fs) => fs.lstat(file)),
    Effect.map(({ type }) => type === "File"),
    Effect.catchReasons("PlatformError", {
      NotFound: () => Effect.succeed(false),
      BadResource: () => Effect.succeed(false),
    }),
  );

const readIn = Effect.fnUntraced(function* readIn(root: string, path: string) {
  const fs = yield* FileSystem.FileSystem;
  const join = yield* Path.Path;
  const file = join.join(root, path);
  const regular = yield* isRegularFile(file);
  if (!regular) {
    return [];
  }
  const bytes = yield* fs.readFile(file);
  const read: ReadFile = { path, text: new TextDecoder().decode(bytes) };
  return [read];
});

const filesIn = (root: string): Place => ({
  secrets: (detector, paths) => detector.scanFiles({ root, paths }),
  native: (rules, paths) =>
    Effect.forEach(paths, (path) => readIn(root, path), { concurrency: 1 }).pipe(
      Effect.map(Arr.flatten),
      Effect.flatMap((files) => checkNative({ root, files, read: {} })(rules)),
    ),
});

/** @internal */
export const lintFiles: Lint = (call) => lintAt(filesIn(call.root))(call);
