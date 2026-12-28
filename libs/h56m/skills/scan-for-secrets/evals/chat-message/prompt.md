Our chat client sends every message to a server that keeps it. Write a module with `@r_masseater/h56m` and `@r_masseater/h56m-rules` that exports `checked(text)`. It takes the text of a message and returns an Effect that succeeds with the same text when the Betterleaks rules find no secret in it, and fails when they find one.

- The `message` of the failure lists each finding as `<line>:<column> <rule id>`, and it never holds the secret, because the client logs it.
- A message that could not be scanned must not be sent either.

## Starting files

A project with `@r_masseater/h56m`, `@r_masseater/h56m-rules` and `effect` installed and no module yet.
