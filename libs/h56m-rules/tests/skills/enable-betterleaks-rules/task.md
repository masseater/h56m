# Report every Betterleaks rule except the generic one

The repository scans for secrets with `@r_masseater/h56m`. Write a module that exports `settings`, the settings of the `h56m` key, that turns on the Betterleaks rules of `@r_masseater/h56m-rules` and turns off `betterleaks/generic-api-key`.

## Starting files

A project with `@r_masseater/h56m`, `@r_masseater/h56m-rules` and `effect` installed and no module yet.

## Check

[The task check](../../../src/skill-tasks.boundary.test.ts), the describe block `skill task: enable-betterleaks-rules`, resolves the settings for `src/github.ts` and `src/aws.toml`. The rules must include `betterleaks/github-pat` and `betterleaks/aws-access-token` and must not include `betterleaks/generic-api-key`.

To grade a solution, run `H56M_ENABLE_BETTERLEAKS_RULES_CANDIDATE=<module file> vp test run src/skill-tasks.boundary.test.ts` in the package directory. The reference solution, `recommended()` with that one rule off, passes. Settings without `recommended()` fail.
