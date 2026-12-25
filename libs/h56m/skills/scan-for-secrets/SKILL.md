---
name: scan-for-secrets
description: Use when TypeScript code must look for leaked secrets with @r_masseater/h56m, such as a pre-push or pre-commit hook, a CI step or a script that blocks tokens and keys. Covers building the detector with makeDetector and the rules of @r_masseater/h56m-rules, choosing whether to scan the commits a branch adds, the staged changes, the tree of one revision or a plain string, handling H56mError, running the h56m commits command, and reporting findings without printing the secret. For changing which rules run or silencing a false positive, use configure-secret-rules.
---

# scan-for-secrets

h56m is a secret scanner whose engine runs in a native addon. From the command line, `h56m` checks the files of the repository and `h56m commits <range>` checks the lines that the commits of a range add and the messages of those commits. From code, `makeDetector` builds a detector from rules, and the detector scans either a string (`scanText`) or a Git repository (`scanGit`). Both return Effect values that fail with `H56mError`.

## Setup

Install the package with its peer `effect` (4.1 or later). Node.js 26.13.1 or later is required, and the addon is built for `darwin-arm64`, `linux-x64-gnu` and `win32-x64-msvc` only; on any other platform the first scan fails with an `H56mError` saying there is no h56m addon for it.

h56m has no rules of its own. Give `makeDetector` the rules to run; `chosenIn` names the rules of a plugin the way a config does, so the Betterleaks rules are `chosenIn("betterleaks", betterleaks())`.

```ts
import { betterleaks } from "@r_masseater/h56m-rules";
import { chosenIn, makeDetector } from "@r_masseater/h56m/detector";
import { Effect } from "effect";

const token = ["ghp", "4Fq8sLm2Zt9Wn6Rb1Yc3Xv7Hk5Pd0Ja8Qe2T"].join("_");

const program = makeDetector({ rules: chosenIn("betterleaks", betterleaks()) }).pipe(
  Effect.flatMap((detector) =>
    detector.scanText({ path: "src/config.ts", text: `const t = "${token}";\n` }),
  ),
);

const findings = await Effect.runPromise(program);
// [{ rule: "betterleaks/github-pat", path: "src/config.ts", line: 1, column: 12, endLine: 1,
//    endColumn: 51, confidence: "high", secret: "ghp_…", digest: "87eade64…", encoded: false }]
```

The setup works when this prints one `betterleaks/github-pat` finding. An empty array here means the detector has no rules: check the `rules` you gave first.

## Core Patterns

### Choose what to scan

`scanGit({ root, source })` takes the repository directory and one of four sources:

- `{ type: "history", bases: ["origin/main", "main"], head: "HEAD" }` scans the commits reachable from `head` and not from the first base that resolves, and in each commit only the lines it adds. Findings carry the `commit`.
- `{ type: "history", head: "HEAD" }` scans every commit reachable from `head`.
- `{ type: "staged" }` scans the files in the index that differ from `HEAD`, only the added lines.
- `{ type: "snapshot", revision: "HEAD" }` scans every file of the tree of that revision.

Pick `history` with a base for a pre-push hook or a CI job on pushed commits, `staged` for a pre-commit hook, and `snapshot` for a one-time audit of the current files. `scanText({ path, text })` scans a string you already hold, such as a chat message or a generated file; `path` is what path filters and path rules see.

Findings of `scanGit` are sorted by path, line and column, and a secret that several commits add to the same path under the same rule is reported once. A merge adds only the lines that none of its parents has, so merging `main` into a branch does not report what `main` already held.

From a task or a hook that needs no code, `h56m commits origin/main..HEAD` scans the same range with the `h56m` key of `vite.config.ts`, and `h56m staged` scans the staged changes, for a pre-commit hook. Both follow every setting of the key as `h56m` does, the `filter` of a preset and the rules written in Rust included, and report a finding when it is on a line that the changes add.

`h56m commits` also reports a secret in the message of a commit, at a place such as `コミット 48c5256a1b2c の文:3:8`, because a squash merge copies the messages of a branch to `main`. A message has no path, so `ignores` and `overrides` do not apply to it and a filter sees an empty `attributes["path"]`. Rewrite the commit to take the secret out.

`A..` is `A..HEAD`, and `h56m commits HEAD` reads every commit of `HEAD`. When `A` is not in the clone, such as the all-zero id of a first push, every commit of the head is read. `h56m commits` without a range, `A...B`, an empty argument and a second one are refused.

### Block the commits a branch adds

```ts
import { betterleaks } from "@r_masseater/h56m-rules";
import { chosenIn, makeDetector } from "@r_masseater/h56m/detector";
import { Effect } from "effect";

type Detector = Effect.Success<ReturnType<typeof makeDetector>>;

export const pushedSecrets = (root: string): ReturnType<Detector["scanGit"]> =>
  makeDetector({ rules: chosenIn("betterleaks", betterleaks()) }).pipe(
    Effect.flatMap((detector) =>
      detector.scanGit({
        root,
        source: { type: "history", bases: ["origin/main", "main"], head: "HEAD" },
      }),
    ),
  );

const found = await Effect.runPromise(pushedSecrets(process.cwd()));
for (const { rule, path, line, commit, digest } of found) {
  console.error(`${path}:${line} ${rule} sha256:${digest} (commit ${commit?.slice(0, 12)})`);
}
process.exitCode = found.length === 0 ? 0 : 1;
```

`bases` is a list of fallbacks: h56m uses the first entry that resolves and skips the rest. List the remote branch first and the local branch after it.

### Handle failures

`makeDetector` fails with `H56mError` when a rule is invalid (a bad regex, a duplicate rule id). `scanGit` fails with `H56mError` when `head` or `revision` does not resolve or when the repository lacks objects the scan needs. These are Effect failures, not thrown exceptions: inside Effect, handle them with `Effect.catchTag("H56mError", …)`; `Effect.runPromise` rejects with the error, whose `message` names the cause, such as `h56m.git could not lint: Error: unknown revision "nope"`.

Treat a failure as a failed check. A hook that turns an `H56mError` into "no findings" lets every secret through.

## Common Mistakes

### Printing `finding.secret`

Wrong:

```ts
console.error(`${finding.path}:${finding.line} ${finding.secret}`);
```

Right:

```ts
console.error(`${finding.path}:${finding.line} ${finding.rule} sha256:${finding.digest}`);
```

`secret` is the raw value. Printed to a terminal or a CI log, the scan leaks what it was meant to stop. `digest` is the lowercase SHA-256 hex of the secret, enough to identify it and the value `ignoredSecrets` takes.

### HIGH: Building the detector without rules

Wrong:

```ts
const detector = makeDetector({ rules: [] });
```

Right:

```ts
const detector = makeDetector({ rules: chosenIn("betterleaks", betterleaks()) });
```

With no rules the detector builds, and every scan returns `[]`. Nothing tells you the check is empty.

### HIGH: A base that never resolves

Wrong:

```ts
const source = { type: "history", bases: ["origin/main"], head: "HEAD" } as const;
```

Right:

```ts
const source = { type: "history", bases: ["origin/main", "main"], head: "HEAD" } as const;
```

A base that does not resolve is skipped without an error. When none resolves, `history` scans every commit reachable from `head`, so a checkout without `origin/main` reports secrets that the branch did not add. Name a base that exists in that checkout, or fetch it first.

### HIGH: Scanning history in a shallow clone

`history` compares each commit with its parents. When a commit of the range has lost its parents in a shallow clone, the scan fails with `this shallow clone has no history before commit …, so the lines that the commit adds are unknown. Run git fetch --unshallow`. Fetch the history first, such as with `fetch-depth: 0` of `actions/checkout`. A range that lies in the clone with the parents of its commits is scanned as usual.

In a partial clone, Git first fetches the files that the range needs, so the scan must reach the remote. When it cannot, it fails with `git could not fetch the files that this partial clone lacks`.

### MEDIUM: Expecting `history` or `staged` to read whole files

Both report only lines that the commit or the index adds. A secret on a line that an earlier commit already added is not reported again when a later commit edits other lines of the same file. Scan a `snapshot` when you need every file as it is now.

## Completion

The task is done when:

1. A scan of a string or a test repository that holds a known token (build it from parts, as above) returns a finding with the expected `rule` and `path`, and a clean input returns `[]`.
2. A revision that does not exist makes `scanGit` fail with `H56mError`, and your code reports that as a failure.
3. Nothing your code prints contains `finding.secret`.

To tune which rules run, ignore a known value or exclude paths, read <skill:@r_masseater/h56m#configure-secret-rules>.

## 出典

- [makeDetector, chosenIn, scanText and scanGit](../../src/detector.ts)
- [what a finding holds and which commits a scan reads](../../src/finding.ts)
- [the commits and staged commands](../../src/commits.ts)
- [how a range is read](../../src/range.ts)
- [the tests of the detector](../../src/detector.boundary.test.ts)
- [the Git sources](../../native/core/src/scan_git/mod.rs)
- [the native error messages](../../native/node/src/scan_secrets/mod.rs)
