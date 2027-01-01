# @r_masseater/h56m

![Logo](https://raw.githubusercontent.com/masseater/h56m/main/.github/logo.svg)

A secret scanner for a [Vite+](https://viteplus.dev) repository that finds leaked tokens and keys in its files and in the lines that commits add, and reports them as findings of `vp run verify`. It holds no rules itself: they come from plugins such as [`@r_masseater/h56m-rules`](https://www.npmjs.com/package/@r_masseater/h56m-rules), which ships the rules of [Betterleaks](https://betterleaks.com) (see also [gitleaks](https://gitleaks.io)), or from rules you write.

## Core Concepts

- **Rule**: a pattern for one kind of secret. The scanner has none, so they come from plugins or your own.
- **Finding**: a secret in a file that Git does not ignore, in a line that a commit adds or in the message of a commit.
- **Filter**: an expression that drops the findings of some paths or lines. No setting takes a list of values to skip: a real secret is revoked and removed, and a rule that takes something else for a secret is changed.

## Usage

Requires Node.js 26.13.1 or later and Vite+ 1.10 or later. The addon is built for `darwin-arm64`, `linux-x64-gnu` and `win32-x64-msvc`.

```sh
vp add -D @r_masseater/h56m @r_masseater/h56m-rules
```

Turn the rules on in the `h56m` key of `vite.config.ts` and run it as a task:

```ts
import { h56m } from "@r_masseater/h56m";
import { recommended } from "@r_masseater/h56m-rules";
import { defineConfig } from "@r_masseater/vpa";

export default defineConfig({
  h56m: { extends: [recommended()], ignores: ["tests/fixtures/**"] },
  run: { tasks: { h56m: h56m().task } },
});
```

The key takes `extends`, `plugins`, `rules`, `overrides` and `ignores` like every vpa linter, plus `filter`. A run with no rule on fails, because a scanner without rules reports nothing.

```sh
vp run h56m
vp run --no-cache h56m commits origin/main..HEAD
vp run --no-cache h56m staged
```

Keep `--no-cache` for `commits` and `staged`: `vp run` does not notice a new commit or a change of the index, and would repeat its last answer.

`h56m` checks the files of the repository that Git does not ignore. `h56m commits <range>` checks the lines that the commits of the range add and the messages of those commits, for a pre-push hook or a CI job. `h56m staged` checks the lines that the staged changes add, for a pre-commit hook. All three follow the same settings. `h56m commits` needs the parents of every commit in the range, so fetch them in a shallow clone.

## Skills

The package ships agent skills in `skills/`. Add `permissions: { "@r_masseater/h56m": { skills: true } }` to `pnpm-workspace.yaml` and `vp install` links them into the skill directories of your agents.

- [configure-secret-rules](skills/configure-secret-rules/SKILL.md)
- [scan-for-secrets](skills/scan-for-secrets/SKILL.md)

## License

MIT, and CC-BY-SA-4.0 for the word-frequency data. See `THIRD-PARTY-NOTICES.txt`.
