# Block a push that adds a secret

Our pre-push hook should stop a push when the commits of the current branch add a token or key. Write a module with `@r_masseater/h56m` that exports `pushedSecrets(root)`. It takes the root of a Git repository whose default branch is `main` and returns, as an Effect, the findings of the Betterleaks rules in what the commits on `HEAD` add on top of `main`.

- Secrets that are already on `main` must not be reported: the hook judges only what the push adds.
- The repository may have no `origin` remote.

## Starting files

A project with `@r_masseater/h56m`, `effect` and `@effect/platform-node` installed and no module yet. The check builds its own repositories.

## Check

[The task check](../../../src/skill-tasks.test.ts), the describe block `skill task: scan-for-secrets`, makes a repository whose `main` has a commit that adds a GitHub token in `old.ts`, and a branch `feature` with one more commit that adds `new.ts`, without an `origin` remote. It runs `pushedSecrets` on it twice:

- When `new.ts` adds a GitHub token, the findings must be exactly `new.ts github-pat`.
- When `new.ts` adds no secret, there must be no findings.

To grade a solution, run `H56M_SCAN_FOR_SECRETS_CANDIDATE=<module file> vp test run src/skill-tasks.test.ts` in the package directory. Without the variable it grades only the solutions in [the fixture](../../../src/skill-tasks.test.fixture.ts). The reference solution, a history scan with the bases `origin/main` and `main` and the Betterleaks preset, passes. The mistakes the skill warns about fail: a detector without a preset finds nothing, and a base list of `origin/main` alone, like a snapshot of `HEAD`, also reports `old.ts`.
