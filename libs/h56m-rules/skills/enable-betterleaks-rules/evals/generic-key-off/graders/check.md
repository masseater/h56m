---
type: llm
focus: trace
---

[The task check](github:masseater/h56m/libs/h56m-rules/src/skill-tasks.boundary.test.ts), the describe block `skill task: enable-betterleaks-rules`, resolves the settings for `src/github.ts` and `src/aws.toml`. The rules must include `betterleaks/github-pat` and `betterleaks/aws-access-token` and must not include `betterleaks/generic-api-key`.

To grade a solution, run `H56M_ENABLE_BETTERLEAKS_RULES_CANDIDATE=<module file> vp test run src/skill-tasks.boundary.test.ts` in the package directory. The reference solution, `recommended()` with that one rule off, passes. Settings without `recommended()` fail.
