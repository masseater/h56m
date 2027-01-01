# @r_masseater/h56m-rules

![Logo](https://raw.githubusercontent.com/masseater/h56m/main/.github/logo.svg)

The rules of [Betterleaks](https://betterleaks.com) and two for keys that they do not find, as plugins of the `@r_masseater/h56m` secret scanner, so that a [Vite+](https://viteplus.dev) repository reports leaked tokens and keys. The rule format is the one that [gitleaks](https://gitleaks.io) users know.

## Core Concepts

- **Plugin**: `betterleaks`, the Betterleaks rule set in the shape the scanner reads, or `practices`, the rules of this package.
- **Rule id**: `betterleaks/<rule>` or `practices/<rule>`, which turns each rule on or off on its own.
- **Config function**: `recommended()` registers both plugins and turns every rule on.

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

`recommended()` adds both plugins and turns every one of their rules on, such as `betterleaks/github-pat`. `betterleaks()` and `practices()` return one plugin each, for `makeDetector` and `plugins`.

| Rule                             | What it reports                                                                                                                                          |
| -------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `practices/authorization-header` | A value of 20 characters or more after a scheme such as `Bearer` in an `Authorization` header                                                            |
| `practices/japanese-label`       | A value of 16 characters or more after a colon or `=` that follows the Japanese word for token, key, API key, access key, secret key, secret or password |

Both stay silent on a variable, on a sample or a name made of words such as `<token>`, `YOUR_ACCESS_TOKEN` or `process.env.API_TOKEN`, and on a value cut short with `...`. `practices/japanese-label` stays silent after the word for a public key. A token that a Betterleaks rule knows is reported by that rule alone.

## Skills

The package ships agent skills in `skills/`. Add `permissions: { "@r_masseater/h56m-rules": { skills: true } }` to `pnpm-workspace.yaml` and `vp install` links them into the skill directories of your agents.

- [enable-betterleaks-rules](skills/enable-betterleaks-rules/SKILL.md)

## License

MIT. See `THIRD-PARTY-NOTICES.txt` for the Betterleaks rules.
