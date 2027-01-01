---
type: llm
focus: trace
---

[The task check](github:masseater/h56m/libs/h56m-rules/src/skill-tasks.boundary.test.ts), the describe block `skill task: enable-betterleaks-rules`, runs the scanner with the settings on a small repository. A GitHub token must give `betterleaks/github-pat` and an AWS access key must give `betterleaks/aws-access-token`. A key that only `betterleaks/generic-api-key` finds must give no finding.

To grade a solution, run `H56M_ENABLE_BETTERLEAKS_RULES_CANDIDATE=<module file> vp test run src/skill-tasks.boundary.test.ts` in the package directory. The reference solution, `recommended()` with that one rule off, passes. Settings without `recommended()` fail, and so does `recommended()` as it is.
