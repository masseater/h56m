# Silence test fixtures and add a rule for our own keys

The repository scans for secrets with `@r_masseater/h56m` and the Betterleaks rules. Write a module that exports `config`, an `H56mConfig`, so that:

- Fake GitHub tokens in files under `tests/fixtures/` are no longer reported.
- A real GitHub token anywhere else, such as `src/`, is still reported.
- Our own live API keys, `acme_live_` followed by 24 letters or digits, are reported under the rule ID `acme-live-key` in the files that are not fixtures.
- Everything else the Betterleaks rules report keeps being reported.

## Starting files

The current config extends the Betterleaks preset and nothing else: `{ extend: { path: betterleaks } }`, with `betterleaks` from `@r_masseater/h56m/presets`.

## Check

[The task check](../../../src/skill-tasks.test.ts), the describe block `skill task: configure-secret-rules`, builds a detector from the config and scans single files with it. A GitHub token in `tests/fixtures/github.ts` must give no finding. A GitHub token in `src/github.ts` must give `github-pat`, an AWS access key in `src/aws.toml` must give `aws-access-token`, and an Acme live key in `src/acme.ts` and in `deploy/acme.ts` must give `acme-live-key`.

To grade a solution, run `H56M_CONFIGURE_SECRET_RULES_CANDIDATE=<module file> vp test run src/skill-tasks.test.ts` in the package directory. Without the variable it grades only the solutions in [the fixture](../../../src/skill-tasks.test.fixture.ts). The reference solution, the preset with a filter on `tests/fixtures/` and an added rule with the keyword `acme_live_`, passes. The starting config fails, and so do the mistakes the skill warns about: rules without the preset, turning off `github-pat` instead of filtering the path, and a keyword that the key does not contain.
