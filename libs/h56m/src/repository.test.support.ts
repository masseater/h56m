import {
  Array as Arr,
  Effect,
  FileSystem,
  Function as Fn,
  Path,
  Record as Rec,
  String as Str,
} from "effect";
import type { PlatformError, Scope } from "effect";
import { ChildProcess, ChildProcessSpawner } from "effect/process";

/**
 * Argument count that switches the dual helpers between data-first and data-last calls.
 * @hime5 h56m.test.repository.data-first-arity
 */
const DATA_FIRST_ARITY = 2;

/**
 * Fake GitHub personal access token that the scanners must find in committed files.
 * @internal
 * @hime5 h56m.test.repository.token
 */
export const TOKEN = Arr.join(["ghp", "4Fq8sLm2Zt9Wn6Rb1Yc3Xv7Hk5Pd0Ja8Qe2T"], "_");

/**
 * Services a test needs to create and change a git repository on disk.
 * @internal
 */
export type RepositoryServices =
  | ChildProcessSpawner.ChildProcessSpawner
  | FileSystem.FileSystem
  | Path.Path;

/**
 * File contents keyed by repository-relative path.
 * @internal
 */
export type Files = Readonly<Record<string, string>>;
/**
 * An effect that works on a scratch git repository.
 * @internal
 */
export type Repository<Success> = Effect.Effect<
  Success,
  PlatformError.PlatformError,
  RepositoryServices
>;

/**
 * Git options that set a fixed author and turn off signing so test commits work on any machine.
 * @hime5 h56m.test.repository.identity
 */
const IDENTITY = [
  "-c",
  "user.name=h56m",
  "-c",
  "user.email=h56m@example.invalid",
  "-c",
  "commit.gpgsign=false",
];

/** Runs git in a repository directory and returns its output. */
const gitIn = (root: string, args: readonly string[]): Repository<string> =>
  Effect.gen(function* run() {
    const spawner = yield* ChildProcessSpawner.ChildProcessSpawner;
    const output = yield* spawner.string(
      ChildProcess.make("git", [...IDENTITY, ...args], { cwd: root, stdin: "ignore" }),
    );
    return Str.trim(output);
  });

/** Writes files into a repository directory, creating their folders. */
const writeIn = (root: string, files: Files): Repository<void> =>
  Effect.gen(function* writeAll() {
    const fileSystem = yield* FileSystem.FileSystem;
    const path = yield* Path.Path;
    yield* Effect.forEach(
      Rec.toEntries(files),
      ([name, text]) => fileSystem.writeFileString(path.join(root, name), text),
      { concurrency: 1, discard: true },
    );
  });

/** Writes files, commits everything and returns the new commit id. */
const commitIn = (root: string, files: Files): Repository<string> =>
  writeIn(root, files).pipe(
    Effect.andThen(gitIn(root, ["add", "-A"])),
    Effect.andThen(gitIn(root, ["commit", "-q", "-m", "change"])),
    Effect.andThen(gitIn(root, ["rev-parse", "HEAD"])),
  );

/**
 * Runs git in a repository directory, in data-first or data-last form.
 * @internal
 */
export const git: {
  (args: readonly string[]): (root: string) => Repository<string>;
  (root: string, args: readonly string[]): Repository<string>;
} = Fn.dual(DATA_FIRST_ARITY, gitIn);

/**
 * Writes files into a repository directory, in data-first or data-last form.
 * @internal
 */
export const write: {
  (files: Files): (root: string) => Repository<void>;
  (root: string, files: Files): Repository<void>;
} = Fn.dual(DATA_FIRST_ARITY, writeIn);

/**
 * Commits files into a repository and returns the commit id, in data-first or data-last form.
 * @internal
 */
export const commit: {
  (files: Files): (root: string) => Repository<string>;
  (root: string, files: Files): Repository<string>;
} = Fn.dual(DATA_FIRST_ARITY, commitIn);

/**
 * Fresh git repository on main in a temporary directory removed when the scope closes.
 * @internal
 * @hime5 h56m.test.repository.empty-repository
 */
export const emptyRepository: Effect.Effect<
  string,
  PlatformError.PlatformError,
  RepositoryServices | Scope.Scope
> = Effect.gen(function* emptyRepository() {
  const fileSystem = yield* FileSystem.FileSystem;
  const root = yield* fileSystem.makeTempDirectoryScoped({ prefix: "h56m-" });
  yield* gitIn(root, ["init", "-q", "-b", "main"]);
  return root;
});
