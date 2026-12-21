# Secret scanner for vite.config.ts

Follow `mstyle`, a skill in the `mstyle` plugin of [masseater/agent-plugins](github:masseater/agent-plugins) that says which skills to load in each situation. The project settings of Claude Code enable that plugin and `mstyle-principles`, and `vp install` puts the other skills in `.agents/skills/`.

Each workspace has its own AGENTS.md describing it and the rules that apply only there. Read it before changing that workspace.

This repository holds the secret scanner that masseater publishes to npm under `@r_masseater/*`, and its official rules. The scanner is a linter of [masseater/vpa](github:masseater/vpa), built on `@r_masseater/vpa-lintframe`. [masseater/ecosystems](github:masseater/ecosystems) and [masseater/masseater.dev](github:masseater/masseater.dev) use it only through npm.

## Tech stack

The base stack is TypeScript 7, Effect, Rust and Vite+.

## Commands

- `vp run verify` runs every check in this repository except the tests. The pre-push hook and the stop hook run it.
- `vp run ci` runs verify and every test. The `verify` workflow runs it on each push to main; tests do not run before a push.
- To run one test, run `vp test run <file>` in that package's directory.
- After a change, run `vp test run --since-last-run` at the repository root to run only the tests the change affects.
- Leave versions alone in a pull request. On each push to main, the `release` workflow runs `msch publish dispatch`, which starts the `publish` workflow for every workspace whose version is not out yet and whose dependencies are out with no change since their release, and `msch publish propose`, which opens or updates the release pull request that raises the versions of the workspaces changed since their last release, by Conventional Commits. To publish one workspace by hand, dispatch `publish` on main with its directory under `libs/`.

## Rules

- Build every check of the repository into msch. Do not create checks anywhere else.
- Do not write the owner's email address in this repository.
- A directory under `libs/` is named after its npm package, so `libs/<name>` is `@r_masseater/<name>`.
- The scanner has no rules. Official rules go in their own package, written with the API that the scanner exports and enabled by a function such as `recommended()`.
- Every deviation from an upstream package is temporary. Put it only in the root `pnpm-workspace.yaml` (`overrides`, `patchedDependencies`, `packageExtensions`) and end its line with `# exit: <condition>` that msch-exits can check.
