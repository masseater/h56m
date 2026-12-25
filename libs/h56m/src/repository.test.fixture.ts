import type { defineTool } from "@r_masseater/vpa";
import { Array as Arr, Effect, FileSystem, Path, Record as Rec, String as Str } from "effect";
import type { Scope } from "effect";
import { ChildProcess, ChildProcessSpawner } from "effect/process";

type ToolServices = Effect.Services<
  ReturnType<NonNullable<Parameters<typeof defineTool>[0]["check"]>>
>;

/** @internal */
export type FixtureServices = ToolServices | Scope.Scope;

export type Files = Readonly<Record<string, string>>;

/** @hime5 h56m.test.repository.token */
export const TOKEN = Arr.join(["ghp", "4Fq8sLm2Zt9Wn6Rb1Yc3Xv7Hk5Pd0Ja8Qe2T"], "_");

/** @hime5 h56m.test.repository.leak */
export const LEAK = `export const token = "${TOKEN}";\n`;

/** @hime5 h56m.test.repository.identity */
const IDENTITY = [
  "-c",
  "user.name=h56m",
  "-c",
  "user.email=h56m@example.invalid",
  "-c",
  "commit.gpgsign=false",
];

/** @internal */
export const gitIn = (
  root: string,
  args: readonly string[],
): Effect.Effect<string, never, ChildProcessSpawner.ChildProcessSpawner> =>
  Effect.gen(function* git() {
    const spawner = yield* ChildProcessSpawner.ChildProcessSpawner;
    const output = yield* spawner.string(
      ChildProcess.make("git", [...IDENTITY, ...args], { cwd: root, stdin: "ignore" }),
    );
    return Str.trim(output);
  }).pipe(Effect.orDie);

/** @internal */
export const writeFiles = (
  root: string,
  files: Files,
): Effect.Effect<void, never, FileSystem.FileSystem | Path.Path> =>
  Effect.gen(function* write() {
    const fs = yield* FileSystem.FileSystem;
    const path = yield* Path.Path;
    yield* Effect.forEach(
      Rec.toEntries(files),
      ([file, text]) => {
        const target = path.join(root, file);
        return fs
          .makeDirectory(path.dirname(target), { recursive: true })
          .pipe(Effect.andThen(fs.writeFileString(target, text)));
      },
      { concurrency: 1, discard: true },
    );
  }).pipe(Effect.orDie);

/** @internal */
export const emptyDirectory: Effect.Effect<string, never, FixtureServices> = Effect.gen(
  function* directory() {
    const fs = yield* FileSystem.FileSystem;
    return yield* fs.makeTempDirectoryScoped({ prefix: "h56m-test-" });
  },
).pipe(Effect.orDie);

/** @internal */
export const repository = (files: Files): Effect.Effect<string, never, FixtureServices> =>
  Effect.gen(function* create() {
    const root = yield* emptyDirectory;
    yield* writeFiles(root, files);
    yield* gitIn(root, ["init", "-q", "-b", "main"]);
    return root;
  });

/** @internal */
export const commitFiles = (
  root: string,
  files: Files,
): Effect.Effect<string, never, FixtureServices> =>
  Effect.gen(function* commit() {
    yield* writeFiles(root, files);
    yield* gitIn(root, ["add", "-A"]);
    yield* gitIn(root, ["commit", "-q", "--allow-empty", "-m", "a commit"]);
    return yield* gitIn(root, ["rev-parse", "HEAD"]);
  });
