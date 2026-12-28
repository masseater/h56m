---
name: scan-for-secrets
description: Use when TypeScript code must look for leaked secrets in a text it holds with @r_masseater/h56m, such as a chat message, a log or a generated file that is about to be sent or saved, or when a hook or a CI step must stop a commit that adds one. Covers building the detector with makeDetector and the rules of @r_masseater/h56m-rules, refusing a text that holds a secret, handling H56mError, reporting findings without printing the secret, and what the commands h56m, h56m commits and h56m staged read. For changing which rules run or silencing a false positive, use configure-secret-rules.
---

# scan-for-secrets

h56m is a secret scanner whose engine runs in a native addon. From code, `makeDetector` builds a detector from rules and `scanText` of the detector scans a string. Both return Effect values that fail with `H56mError`. The files and the commits of a repository are scanned by the commands `h56m`, `h56m commits` and `h56m staged` alone.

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
//    endColumn: 51, confidence: "high", secret: <redacted>, digest: "87eade64…", encoded: false,
//    excerpt: 'const t = "****************************************";' }]
```

The setup works when this prints one `betterleaks/github-pat` finding. `path` is what path filters and path rules see.

`line` and `column` count from 1. `column` and `endColumn` count UTF-16 units, as the index of a JavaScript string does, and include the character at `endColumn`, so on one line `line.slice(column - 1, endColumn)` is the text the rule matched. That text is the value or holds it, such as `apiKey = "…"`; when `encoded` is `true`, it is the encoded text that the value was decoded from.

`excerpt` is the line on which the finding starts, with every value found on it replaced by `*` of the same length, so it can be printed next to the place.

## Core Patterns

### Refuse a text that holds a secret

```ts
import { betterleaks, practices } from "@r_masseater/h56m-rules";
import { chosenIn, makeDetector } from "@r_masseater/h56m/detector";
import { Data, Effect } from "effect";

class SecretFound extends Data.TaggedError("SecretFound")<{ readonly message: string }> {}

const rules = [...chosenIn("betterleaks", betterleaks()), ...chosenIn("practices", practices())];

export const checked = (text: string) =>
  makeDetector({ rules }).pipe(
    Effect.flatMap((detector) => detector.scanText({ path: "message.md", text })),
    Effect.flatMap((found) => {
      if (found.length === 0) {
        return Effect.succeed(text);
      }
      const places = found.map(({ rule, line, column }) => `${line}:${column} ${rule}`);
      return Effect.fail(new SecretFound({ message: places.join("\n") }));
    }),
  );
```

The plugin `practices` adds what no Betterleaks rule finds: a key in an `Authorization` header and a key after a Japanese label such as `トークン:`.

### Scan a repository with the commands

```sh
vp run h56m
vp run --no-cache h56m commits origin/main..HEAD
vp run --no-cache h56m staged
```

They run the task `h56m` that <skill:@r_masseater/h56m#configure-secret-rules> sets up. Without `--no-cache`, `vp run` repeats its last answer for `commits` and `staged`, because it does not notice a new commit or a change of the index.

`h56m` checks every file that Git does not ignore, as it is now. `h56m commits origin/main..HEAD` checks the lines that the commits of the range add and the messages of those commits, for a pre-push hook or a CI job, and `h56m staged` the lines that the staged changes add, for a pre-commit hook. All three follow every setting of the `h56m` key of `vite.config.ts`, the `filter` of a preset and the rules written in Rust included.

A merge adds only the lines that none of its parents has, so merging `main` into a branch does not report what `main` already held. A secret that several commits add to the same path under the same rule is reported once.

A secret in the message of a commit is reported at a place such as `コミット 48c5256a1b2c の文:3:8`, because a squash merge copies the messages of a branch to `main`. A message has no path, so `ignores` and `overrides` do not apply to it and a filter sees an empty `attributes["path"]`. Rewrite the commit to take the secret out.

`A..` is `A..HEAD`, and `h56m commits HEAD` reads every commit of `HEAD`. When `A` is not in the clone, such as the all-zero id of a first push, every commit of the head is read. `h56m commits` without a range, `A...B`, an empty argument and a second one are refused.

### Handle failures

`makeDetector` fails with `H56mError` when it gets no rule or an invalid one (a bad regex, a duplicate rule id). It is an Effect failure, not a thrown exception: inside Effect, handle it with `Effect.catchTag("H56mError", …)`; `Effect.runPromise` rejects with the error, whose `message` names the cause, such as `h56m could not lint: Error: local/bad: invalid regex "("`.

Treat a failure as a failed check. Code that turns an `H56mError` into "no findings" lets every secret through.

## Common Mistakes

### Printing the value of a finding

Wrong:

```ts
console.error(`${finding.path}:${finding.line} ${Redacted.value(finding.secret)}`);
```

Right:

```ts
console.error(`${finding.path}:${finding.line} ${finding.rule} sha256:${finding.digest}`);
```

`secret` is a `Redacted` of Effect, so a finding that is logged or turned into JSON shows `<redacted>`. `Redacted.value(finding.secret)` takes the value out for a program that compares it or cuts it from the text. Printed to a terminal or a CI log, the scan leaks what it was meant to stop. `digest` is the lowercase SHA-256 hex of the secret, enough to identify it and the value `ignoredSecrets` takes.

### HIGH: Running `h56m commits` in a shallow clone

The command compares each commit with its parents. When a commit of the range has lost its parents in a shallow clone, it fails with `this shallow clone has no history before commit …, so the lines that the commit adds are unknown. Run git fetch --unshallow`. Fetch the history first, such as with `fetch-depth: 0` of `actions/checkout`. A range that lies in the clone with the parents of its commits is scanned as usual.

In a partial clone, Git first fetches the files that the range needs, so the command must reach the remote. When it cannot, it fails with `git could not fetch the files that this partial clone lacks`.

### MEDIUM: Expecting `h56m commits` or `h56m staged` to read whole files

Both report only what the commits or the index add. A secret on a line that an earlier commit already added is not reported again when a later commit edits other lines of the same file. Run `h56m` for every file as it is now.

## Completion

The task is done when:

1. A scan of a text that holds a known token (build it from parts, as above) returns a finding with the expected `rule`, and a clean text returns `[]`.
2. Your code reports a failure of the scan as a failure.
3. Nothing your code prints or saves holds the value of a finding.

To tune which rules run, ignore a known value or exclude paths, read <skill:@r_masseater/h56m#configure-secret-rules>.

## 出典

- [makeDetector, chosenIn and scanText](../../src/detector.ts)
- [what a finding holds](../../src/finding.ts)
- [the tests of the detector](../../src/detector.boundary.test.ts)
- [the commits and staged commands](../../src/commits.ts)
- [how a range is read](../../src/range.ts) and [the commits of a range](../../native/core/src/scan_git/mod.rs)
