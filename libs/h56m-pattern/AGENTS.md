# @r_masseater/h56m-pattern

This private workspace is the crate `h56m-pattern`. `read` turns a regular expression in the Go syntax of Betterleaks into a `Hir`, and `Matcher` finds its matches with lazy automata. The crates of the engine match text only through it, so nothing else depends on the automata of `regex-automata`.

- Keep the meaning of a pattern that Go gives it. The tests compare the result with the `regex` crate on random patterns.
