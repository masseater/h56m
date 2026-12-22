# @r_masseater/h56m-rules

![Logo](https://raw.githubusercontent.com/masseater/h56m/main/logo.svg)

The rules of [Betterleaks](https://betterleaks.com) as a plugin of the `@r_masseater/h56m` secret scanner, so that a [Vite+](https://viteplus.dev) repository reports the tokens and keys that Betterleaks knows. The rule format is the one that [gitleaks](https://gitleaks.io) users know.

## Core Concepts

- **Plugin**: `betterleaks`, the Betterleaks rule set in the shape the scanner reads.
- **Rule id**: `betterleaks/<rule>`, which turns each rule on or off on its own.
- **Config function**: `recommended()` registers the plugin and turns every rule on.

## Usage

Requires Node.js 26.13.1 or later and Vite+ 1.10 or later.

```sh
vp add -D @r_masseater/h56m @r_masseater/h56m-rules
```

Put `recommended()` in `extends` of the `h56m` key of `vite.config.ts`:

```ts
import { h56m } from "@r_masseater/h56m";
import { recommended } from "@r_masseater/h56m-rules";
import { defineConfig } from "@r_masseater/vpa";

export default defineConfig({
  h56m: {
    extends: [recommended()],
    rules: { "betterleaks/generic-api-key": "off" },
  },
  run: { tasks: { h56m: h56m().task } },
});
```

`recommended()` adds the plugin `betterleaks` and turns every one of its rules on as `betterleaks/<rule>`, such as `betterleaks/github-pat`. `betterleaks()` returns the plugin, for `makeDetector` and `plugins`.

## Skills

- [enable-betterleaks-rules](skills/enable-betterleaks-rules/SKILL.md)

## License

MIT. See `THIRD-PARTY-NOTICES.txt` for the Betterleaks rules.
