# Silence test fixtures and add a rule for our own keys

The repository scans for secrets with `@r_masseater/h56m` and the Betterleaks rules. Write a module that exports `settings`, the settings of the `h56m` key, so that:

- Fake GitHub tokens in files under `tests/fixtures/` are no longer reported.
- A real GitHub token anywhere else, such as `src/`, is still reported.
- Our own live API keys, `acme_live_` followed by 24 letters or digits, are reported under the rule `local/acme-live-key` in the files that are not fixtures.
- Everything else the Betterleaks rules report keeps being reported.

## Starting files

The current settings extend the Betterleaks rules and nothing else: `{ extends: [recommended()] }`, with `recommended` from `@r_masseater/h56m-rules`.

## Check

[The task check](../../../../h56m-rules/src/skill-tasks.boundary.test.ts), the describe block `skill task: configure-secret-rules`, resolves the settings for single files and scans them. A GitHub token in `tests/fixtures/github.ts` must give no finding. A GitHub token in `src/github.ts` must give `betterleaks/github-pat`, an AWS access key in `src/aws.toml` must give `betterleaks/aws-access-token`, and an Acme live key in `src/acme.ts` and in `deploy/acme.ts` must give `local/acme-live-key`.

To grade a solution, run `H56M_CONFIGURE_SECRET_RULES_CANDIDATE=<module file> vp test run src/skill-tasks.boundary.test.ts` in the directory of `@r_masseater/h56m-rules`. Without the variable it grades only the solutions in [the fixture](../../../../h56m-rules/src/skill-tasks.test.fixture.ts). The reference solution, the recommended rules with a filter on `tests/fixtures/` and an added rule with the keyword `acme_live_`, passes. The starting settings fail, and so do the mistakes the skill warns about: rules without `recommended()`, turning off `betterleaks/github-pat` instead of filtering the path, and a keyword that the key does not contain.
