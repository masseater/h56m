import { layer as platformLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import { Effect, FileSystem, Option } from "effect";
import { ChildProcess, ChildProcessSpawner } from "effect/process";
import { expect } from "vite-plus/test";

import { countCommits } from "./range.ts";

/** @hime5 h56m.test.range.one */
const ONE = 1;

/** @hime5 h56m.test.range.commit */
const COMMIT = [
  "-c",
  "user.name=fixture",
  "-c",
  "user.email=fixture@example.com",
  "commit",
  "-q",
  "--allow-empty",
  "-m",
  "first",
];

/** @hime5 h56m.test.range.counts */
const countsOnlyWhatGitCounted = Effect.gen(function* countsOnlyWhatGitCounted() {
  const fs = yield* FileSystem.FileSystem;
  const spawner = yield* ChildProcessSpawner.ChildProcessSpawner;
  const root = yield* fs.makeTempDirectoryScoped({ prefix: "h56m-range-" });
  yield* Effect.forEach(
    [["init", "-q"], COMMIT],
    (args) => spawner.exitCode(ChildProcess.make("git", args, { cwd: root })),
    { concurrency: 1, discard: true },
  );
  const known = yield* countCommits(root, "HEAD");
  const unknown = yield* countCommits(root, "no-such-branch..HEAD");

  expect(known).toStrictEqual(Option.some(ONE));
  expect(unknown).toStrictEqual(Option.none());
});

layer(platformLayer)("countCommits", (it) => {
  it.effect("returns no count for a range git cannot resolve", () => countsOnlyWhatGitCounted);
});
