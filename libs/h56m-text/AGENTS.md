# @r_masseater/h56m-text

This private workspace is the crate `h56m-text`. It measures a text (lines, UTF-16 columns, entropy, words, tokens) and holds the string functions of Go that the filters need.

- `build.rs` packs the word list in `assets/` and the ranks of `cl100k_base` into tables that the crate embeds. The word list derives from wordfreq and the ranks from tiktoken; `THIRD-PARTY-NOTICES.txt` of `@r_masseater/h56m` names both.
