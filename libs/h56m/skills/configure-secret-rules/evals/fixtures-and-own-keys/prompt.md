The repository scans for secrets with `@r_masseater/h56m` and the Betterleaks rules. Write a module that exports `settings`, the settings of the `h56m` key, so that:

- Fake GitHub tokens in files under `tests/fixtures/` are no longer reported.
- A real GitHub token anywhere else, such as `src/`, is still reported.
- Our own live API keys, `acme_live_` followed by 24 letters or digits, are reported under the rule `local/acme-live-key` in the files that are not fixtures.
- Everything else the Betterleaks rules report keeps being reported.

## Starting files

The current settings extend the Betterleaks rules and nothing else: `{ extends: [recommended()] }`, with `recommended` from `@r_masseater/h56m-rules`.
