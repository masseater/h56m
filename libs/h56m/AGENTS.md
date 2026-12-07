# @r_masseater/h56m

This workspace is a secret scanner. The core is written in Rust (`native/core`) and called from TypeScript through the napi addon (`native/node`). Settings go in the `h56m` key of vite.config.ts.

- The matching engine in `native/core` follows the semantics of Betterleaks: the rule tests of Betterleaks pass against it, and its findings on encoded text match Betterleaks. Keep it that way when changing the scanner, the expression functions, the search windows or the decoders. Do not add rules here.
- Update `THIRD-PARTY-NOTICES.txt` by hand when code or data from another project comes in.
- The engine layers have no rules of their own. Do not add rules or default settings to them; add them to the presets in `src/presets/index.ts`, published as `@r_masseater/h56m/presets`.
- Do not add live validation that sends secrets to services.
- Do not write real secrets, even in tests. Build test tokens by joining parts so that no source holds the whole value.
- Add trace spans to the Rust code. When `OTEL_EXPORTER_OTLP_ENDPOINT` is set, the spans are sent under the caller's trace.
- `vp run native` builds the addon. The tests depend on this task.
- `src/fixtures/` holds every scan made by the Go tests of Betterleaks, recorded from the commit that `presets/upstream/betterleaks.toml` was copied from, with the findings Betterleaks returned. `betterleaks-scans.test.ts` runs them against h56m. Do not edit them by hand; `src/fixtures/README.md` says how to record them again. When a scan stops matching, fix the engine; list it in `betterleaks-scans-known-failures.txt` with the reason only when h56m lacks the option the scan needs.
- Keep the presets free of native code. Anything that needs native code belongs in the engine layers.
- `presets/upstream/betterleaks.toml` is a copy of `config/betterleaks.toml` from Betterleaks at commit `768c4b6a5c6fd9a85bff89435fa4750dd2d814fa` (v2.0.0-rc.17) with its comment lines removed and then formatted by `vp fmt`, kept by hand so that h56m does not depend on how Betterleaks is distributed. Change it here like any other file, and update `THIRD-PARTY-NOTICES.txt` when a new copy comes in.
- Each export is the absolute path of a TOML file in the Betterleaks format.
- `src/presets/fixtures/` holds the tests of every Betterleaks rule, recorded from that same commit. Do not edit them by hand; `src/presets/fixtures/README.md` says how to record them again.
- Scan only the commits being pushed (`origin/main..HEAD`) in pre-push, the staged changes in pre-commit, and the pushed range on main, never the whole history and never in a pull request's CI.
