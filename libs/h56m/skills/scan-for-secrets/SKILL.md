---
name: scan-for-secrets
description: Use when TypeScript code must look for leaked secrets with @r_masseater/h56m, such as a pre-push or pre-commit hook, a CI step or a script that blocks tokens and keys. Covers building the detector with makeDetector and a preset, choosing whether to scan the commits a branch adds, the staged changes, the tree of one revision or a plain string, handling H56mError, and reporting findings without printing the secret. For changing which rules run or silencing a false positive, use configure-secret-rules.
---

# scan-for-secrets

h56m is a secret scanner whose engine runs in a native addon. `makeDetector` builds a detector from a config, and the detector scans either a string (`scanText`) or a Git repository (`scanGit`). Both return Effect values that fail with `H56mError`.

## Setup

Install the package with its peers `effect` (4.1 or later) and `@effect/platform-node`. Node.js 26.13.1 or later is required, and the addon is built for `darwin-arm64`, `linux-x64-gnu` and `win32-x64-msvc` only; on any other platform the first scan fails with an `H56mError` saying there is no h56m addon for it.

h56m has no rules of its own. Always give `extend.path` a preset: `betterleaks` from `@r_masseater/h56m/presets` is the absolute path of the default Betterleaks configuration.

```ts
import { makeDetector } from "@r_masseater/h56m";
import { betterleaks } from "@r_masseater/h56m/presets";
import { Effect } from "effect";

const token = ["ghp", "4Fq8sLm2Zt9Wn6Rb1Yc3Xv7Hk5Pd0Ja8Qe2T"].join("_");

const program = makeDetector({ extend: { path: betterleaks } }).pipe(
  Effect.flatMap((detector) =>
    detector.scanText({ path: "src/config.ts", text: `const t = "${token}";\n` }),
  ),
);

const findings = await Effect.runPromise(program);
// [{ rule: "github-pat", path: "src/config.ts", line: 1, column: 12, endLine: 1, endColumn: 51,
//    confidence: "high", secret: "ghp_…", digest: "87eade64…", encoded: false }]
```

The setup works when this prints one `github-pat` finding. An empty array here means the detector has no rules: check `extend.path` first.

## Core Patterns

### Choose what to scan

`scanGit({ root, source })` takes the repository directory and one of three sources:

| `source`                                                            | Scans                                                                                                              | `commit` on findings |
| ------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------ | -------------------- |
| `{ type: "history", bases: ["origin/main", "main"], head: "HEAD" }` | The commits reachable from `head` and not from the first base that resolves; in each commit only the lines it adds | Yes                  |
| `{ type: "history", head: "HEAD" }`                                 | Every commit reachable from `head`                                                                                 | Yes                  |
| `{ type: "staged" }`                                                | The files in the index that differ from `HEAD`; only the added lines                                               | No                   |
| `{ type: "snapshot", revision: "HEAD" }`                            | Every file of the tree of that revision                                                                            | No                   |

Pick `history` with a base for a pre-push hook or a CI job on pushed commits, `staged` for a pre-commit hook, and `snapshot` for a one-time audit of the current files. `scanText({ path, text })` scans a string you already hold, such as a chat message or a generated file; `path` is what path filters and path rules see.

Findings of `scanGit` are sorted by path, line and column, and a secret that several commits add to the same path under the same rule is reported once.

### Block the commits a branch adds

```ts
import { makeDetector } from "@r_masseater/h56m";
import type { Finding, H56mError } from "@r_masseater/h56m";
import { betterleaks } from "@r_masseater/h56m/presets";
import { Effect } from "effect";

export const pushedSecrets = (root: string): Effect.Effect<readonly Finding[], H56mError> =>
  makeDetector({ extend: { path: betterleaks } }).pipe(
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

`makeDetector` fails with `H56mError` when the config is invalid (a bad regex, a duplicate rule ID, a key the Betterleaks format does not have, an `extend.path` that cannot be read). `scanGit` fails with `H56mError` when `head` or `revision` does not resolve or when the repository lacks objects the scan needs. These are Effect failures, not thrown exceptions: inside Effect, handle them with `Effect.catchTag("H56mError", …)`; `Effect.runPromise` rejects with the `H56mError` instance, whose `message` names the cause, such as `h56m.git could not lint: Error: unknown revision "nope"`.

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

### HIGH: Building the detector without a preset

Wrong:

```ts
const detector = makeDetector();
```

Right:

```ts
const detector = makeDetector({ extend: { path: betterleaks } });
```

With no `extend.path`, the detector holds only the rules listed in `rules`, so `makeDetector()` succeeds and every scan returns `[]`. Nothing tells you the check is empty. The same happens when you list your own `rules` and leave out `extend`.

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

`history` reads the parent of each commit. In a shallow or partial clone (`git rev-parse --is-shallow-repository` prints `true`), the scan fails with `An object with id … could not be found`. Fetch the history the range needs, or scan `{ type: "snapshot", revision: "HEAD" }` there and accept that it reports every file, not only the changes.

### MEDIUM: Expecting `history` or `staged` to read whole files

Both report only lines that the commit or the index adds. A secret on a line that an earlier commit already added is not reported again when a later commit edits other lines of the same file. Scan a `snapshot` when you need every file as it is now.

## Completion

The task is done when:

1. A scan of a string or a test repository that holds a known token (build it from parts, as above) returns a finding with the expected `rule` and `path`, and a clean input returns `[]`.
2. A revision that does not exist makes `scanGit` fail with `H56mError`, and your code reports that as a failure.
3. Nothing your code prints contains `finding.secret`.

To tune which rules run, ignore a known value or exclude paths, read <skill:@r_masseater/h56m#configure-secret-rules>.

## 出典

- [makeDetector, scanText and scanGit](../../src/detector.ts)
- [H56mConfig, GitSource and Finding](../../src/config/types.ts)
- [the presets](../../src/presets/index.ts)
- [the tests of the detector](../../src/detector.test.ts)
- [the Git sources](../../native/core/src/scan_git/mod.rs)
- [the native error messages](../../native/node/src/scan_secrets/mod.rs)
