import { checkNative } from "@r_masseater/vpa-lintframe/addon";
import { Array as Arr, Effect, FileSystem, Option, Path } from "effect";
import type { PlatformError } from "effect";

import { lintAt } from "./lint.ts";
import type { Lint } from "./lint.ts";
import type { Place } from "./place.ts";

/** @hime5 h56m.files.read-file */
interface ReadFile {
  readonly path: string;
  readonly text: string;
}

const isRegularFile = (file: string): Effect.Effect<boolean, never, FileSystem.FileSystem> =>
  Effect.gen(function* regular() {
    const fs = yield* FileSystem.FileSystem;
    const linked = yield* fs.readLink(file).pipe(Effect.option);
    const info = yield* fs.stat(file).pipe(Effect.option);
    return Option.isNone(linked) && Option.exists(info, ({ type }) => type === "File");
  });

const readIn =
  (root: string) =>
  (
    path: string,
  ): Effect.Effect<
    readonly ReadFile[],
    PlatformError.PlatformError,
    FileSystem.FileSystem | Path.Path
  > =>
    Effect.gen(function* read() {
      const fs = yield* FileSystem.FileSystem;
      const join = yield* Path.Path;
      const file = join.join(root, path);
      const regular = yield* isRegularFile(file);
      if (!regular) {
        return [];
      }
      const bytes = yield* fs.readFile(file);
      return [{ path, text: new TextDecoder().decode(bytes) }];
    });

const filesIn = (root: string): Place => ({
  secrets: (detector, paths) => detector.scanFiles({ root, paths }),
  native: (rules, paths) =>
    Effect.forEach(paths, readIn(root), { concurrency: 1 }).pipe(
      Effect.map(Arr.flatten),
      Effect.flatMap((files) => checkNative({ root, files, read: {} })(rules)),
    ),
});

/** @internal */
export const lintFiles: Lint = (call) => lintAt(filesIn(call.root))(call);
