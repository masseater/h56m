# @r_masseater/h56m-rules

This workspace holds the official rules of the h56m secret scanner and the functions that turn them on. It uses only the API that `@r_masseater/h56m` exports, as the rules of any repository do.

- `src/upstream/betterleaks.toml` is a copy of the file betterleaks.toml in the config directory of Betterleaks at commit `bc75d2b1c15aa90276023ec7fd4c61ef5853af76` (v2.0.3) with its comment lines removed and then formatted by `vp fmt`. `src/upstream/betterleaks.json` holds the same rules with the fields h56m reads, so that the package loads them without a TOML parser; `betterleaks.boundary.test.ts` fails when the two differ. Change the TOML first, then the JSON, and update `THIRD-PARTY-NOTICES.txt` when a new copy comes in.
- `src/practices.ts` holds the plugin `practices`, the rules for keys that no Betterleaks rule finds. Before changing one, run it on the masseater repositories and their histories and look at every finding that is new.
- No rule is on by default. `recommended()` returns settings that a repository puts in `extends`.
- `fixtures/` holds the tests of every Betterleaks rule, recorded from that same commit. Do not edit them by hand; `fixtures/recording.md` says how to record them again.
- Do not write real secrets, even in tests. Build test tokens by joining parts so that no source holds the whole value.
- The tests of the skills of both packages are here, because they need the rules as well as the scanner.
