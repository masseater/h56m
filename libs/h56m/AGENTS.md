# @r_masseater/h56m

This workspace is the secret scanner. The matching engine is written in Rust (`native/core`) and called from TypeScript through the napi addon (`native/node`). `src/` defines the linter with `defineLinter` of `@r_masseater/vpa-lintframe`, and `bin/h56m.ts` is the binary, which checks the files of the repository and, with `commits <range>`, the lines that the commits of a range add or, with `staged`, those that the staged changes add. Settings go in the `h56m` key of vite.config.ts.

- The matching engine in `native/core` follows the semantics of Betterleaks: the rule tests of Betterleaks pass against it (`@r_masseater/h56m-rules` runs them), and its findings on encoded text match Betterleaks. Keep it that way when changing the scanner, the expression functions, the search windows or the decoders.
- This package has no rules and no default settings. Official rules go in `@r_masseater/h56m-rules`, written with `defineRule` and `definePlugin` like the rules of any repository.
- A rule written as data (`regex`, `keywords`, `path`, `filter`, `prefilter`, `components`) is matched by the engine in one scan of all the rules that apply to a file. A rule written in Rust is loaded with `nativePlugin` and gets the files of a group, so keep `test-plugin` building against the same `vpa-lintframe` tag that `native/node` uses.
- Update `THIRD-PARTY-NOTICES.txt` by hand when code or data from another project comes in. The engine ports code from Betterleaks (MIT) and embeds a word list derived from wordfreq (CC-BY-SA-4.0).
- Do not add live validation that sends secrets to services.
- Do not write real secrets, even in tests. Build test tokens by joining parts so that no source holds the whole value.
- Add trace spans to the Rust code. When `OTEL_EXPORTER_OTLP_ENDPOINT` is set, the spans are sent under the caller's trace.
- `vp run native` builds the addon. The tests depend on this task.
- `src/fixtures/` holds every scan made by the Go tests of Betterleaks, recorded from the commit that the rules of `@r_masseater/h56m-rules` were copied from, with the findings Betterleaks returned. `betterleaks-scans.boundary.test.ts` runs them against the engine. Do not edit them by hand; `src/fixtures/recording.md` says how to record them again. When a scan stops matching, fix the engine; list it in `betterleaks-scans-known-failures.txt` with the reason only when h56m lacks the option the scan needs, or when Betterleaks places a match that begins with a line break on the line before the text, where h56m reports the line of the text.
- `h56m commits` reads a range of commits such as origin/main..HEAD. Scan only the commits being pushed in pre-push, and the pushed range on main, never the whole history and never in a pull request's CI.
