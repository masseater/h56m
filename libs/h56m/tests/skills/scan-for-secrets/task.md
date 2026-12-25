# Refuse a chat message that holds a secret

Our chat client sends every message to a server that keeps it. Write a module with `@r_masseater/h56m` and `@r_masseater/h56m-rules` that exports `checked(text)`. It takes the text of a message and returns an Effect that succeeds with the same text when the Betterleaks rules find no secret in it, and fails when they find one.

- The `message` of the failure lists each finding as `<line>:<column> <rule id>`, and it never holds the secret, because the client logs it.
- A message that could not be scanned must not be sent either.

## Starting files

A project with `@r_masseater/h56m`, `@r_masseater/h56m-rules` and `effect` installed and no module yet.

## Check

[The task check](../../../../h56m-rules/src/skill-tasks.boundary.test.ts), the describe blocks that begin with `skill task: scan-for-secrets`, runs `checked` on two texts:

- A text without a secret must come back as it is.
- A text with a GitHub token on its second line must fail, with a message that holds `2:23 betterleaks/github-pat` and not the token.

To grade a solution, run `H56M_SCAN_FOR_SECRETS_CANDIDATE=<module file> vp test run src/skill-tasks.boundary.test.ts` in the directory of `@r_masseater/h56m-rules`. Without the variable it grades only the solutions in the check itself. The reference solution, a scan with the rules of the Betterleaks plugin that lists the places, passes. Three mistakes fail: a rule picked by an id without its plugin, a failed scan taken for a clean text, and a message that holds the value.
