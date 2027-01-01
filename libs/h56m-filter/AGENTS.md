# @r_masseater/h56m-filter

This private workspace is the crate `h56m-filter`, the expression language of the keys `filter` and `prefilter` of a rule. `Sources` checks and compiles the expressions when the rules load. `Filters` answers a `filter` for a finding, which the caller hands over as `Facts`, and every `prefilter` for a path.

- `tests/fixtures/betterleaks-filters.jsonl` holds the answers of Betterleaks to 597 filters, recorded as `recording.md` next to it says. A filter gets the answer Betterleaks gives, or is refused when the rules load, with a message that names what to write instead. Never let h56m answer a filter in another way.
- A failure never repeats the secret.
