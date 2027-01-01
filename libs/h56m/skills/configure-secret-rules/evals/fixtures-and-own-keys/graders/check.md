---
type: llm
focus: trace
---

[The task check](github:masseater/h56m/libs/h56m-rules/src/skill-tasks.boundary.test.ts), the describe block `skill task: configure-secret-rules`, runs the scanner with the settings on a small repository. A GitHub token in `tests/fixtures/github.ts` must give no finding. A GitHub token in `src/github.ts` must give `betterleaks/github-pat`, an AWS access key in `src/aws.toml` must give `betterleaks/aws-access-token`, and an Acme live key in `src/acme.ts` and in `deploy/acme.ts` must give `local/acme-live-key`.

To grade a solution, run `H56M_CONFIGURE_SECRET_RULES_CANDIDATE=<module file> vp test run src/skill-tasks.boundary.test.ts` in the directory of `@r_masseater/h56m-rules`. Without the variable it grades only the solutions in [the fixture](github:masseater/h56m/libs/h56m-rules/src/skill-tasks.test.fixture.ts). The reference solutions, the recommended rules with an added rule that has the keyword `acme_live_` and with `ignores`, `overrides` or a filter for `tests/fixtures/`, pass. The starting settings fail, and so do the mistakes the skill warns about: rules without `recommended()`, turning off `betterleaks/github-pat` instead of filtering the path, and a keyword that the key does not contain.
