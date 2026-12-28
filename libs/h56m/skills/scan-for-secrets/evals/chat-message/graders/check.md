---
type: llm
focus: trace
---

[The task check](github:masseater/h56m/libs/h56m-rules/src/skill-tasks.boundary.test.ts), the describe blocks that begin with `skill task: scan-for-secrets`, runs `checked` on two texts:

- A text without a secret must come back as it is.
- A text with a GitHub token on its second line must fail, with a message that holds `2:23 betterleaks/github-pat` and not the token.

To grade a solution, run `H56M_SCAN_FOR_SECRETS_CANDIDATE=<module file> vp test run src/skill-tasks.boundary.test.ts` in the directory of `@r_masseater/h56m-rules`. Without the variable it grades only the solutions in the check itself. The reference solution, a scan with the rules of the Betterleaks plugin that lists the places, passes. Three mistakes fail: a rule picked by an id without its plugin, a failed scan taken for a clean text, and a message that holds the value.
