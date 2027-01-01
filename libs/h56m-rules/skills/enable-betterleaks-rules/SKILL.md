---
name: enable-betterleaks-rules
description: Use when a repository that scans for secrets with @r_masseater/h56m needs the Betterleaks rules, or the rules for keys in Authorization headers and after Japanese labels such as トークン, with recommended() or the betterleaks and practices plugins of @r_masseater/h56m-rules. Covers turning every rule on, turning one off, listing the rule ids, using the rules in makeDetector, and the failure of a scan that has no rule on.
---

# enable-betterleaks-rules

`@r_masseater/h56m-rules` ships the rules of Betterleaks as the plugin `betterleaks`, with one rule per Betterleaks rule such as `betterleaks/github-pat`. Its plugin `practices` has two rules for keys that no Betterleaks rule finds: `practices/authorization-header` for `Authorization: "Bearer <key>"`, and `practices/japanese-label` for a key after `:`, `：` or `=` that follows `トークン`, `鍵`, `API キー`, `アクセスキー`, `シークレットキー`, `シークレット` or `パスワード`. `@r_masseater/h56m` has no rules of its own, so `h56m` and `makeDetector` without a rule fail with `有効なルールが 0 個`.

## Setup

Install `@r_masseater/h56m-rules` next to `@r_masseater/h56m` and put `recommended()` in `extends`:

```ts
import { h56m } from "@r_masseater/h56m";
import { recommended } from "@r_masseater/h56m-rules";
import { defineConfig } from "@r_masseater/vpa";

export default defineConfig({
  h56m: { extends: [recommended()] },
  run: { tasks: { h56m: h56m().task } },
});
```

The setup works when `vp run h56m` prints a finding for a file that holds a GitHub token, and exits with 0 for a clean repository.

## Core Patterns

### Turn one rule off

```ts
export default defineConfig({
  h56m: {
    extends: [recommended()],
    rules: { "betterleaks/generic-api-key": "off" },
  },
});
```

An entry is `"error"` or `"off"`; `"warn"` is rejected. A rule id that its plugin does not have fails before any file is read.

### Use the rules from code

```ts
import { betterleaks, practices } from "@r_masseater/h56m-rules";
import { chosenIn, makeDetector } from "@r_masseater/h56m/detector";

const detector = makeDetector({
  rules: [...chosenIn("betterleaks", betterleaks()), ...chosenIn("practices", practices())],
});
```

`chosenIn("betterleaks", betterleaks())` lists every rule of the plugin under its id, such as `betterleaks/github-pat`. To keep only some of them, filter that list by id.

## Common Mistakes

### HIGH: Giving the scanner no rule

Wrong:

```ts
export default defineConfig({ h56m: {}, run: { tasks: { h56m: h56m().task } } });
```

Right:

```ts
export default defineConfig({
  h56m: { extends: [recommended()] },
  run: { tasks: { h56m: h56m().task } },
});
```

With no rule on, the run fails with `有効なルールが 0 個` rather than passing silently.

### MEDIUM: Naming a rule without its plugin

`rules: { "github-pat": "off" }` names no plugin and fails as an unknown rule. Write `"betterleaks/github-pat"`.

## Completion

The rules are on when:

1. `vp run h56m` runs without an unknown rule id.
2. A file that holds a GitHub token is reported as `betterleaks/github-pat`.

To tune what is reported, read <skill:@r_masseater/h56m#configure-secret-rules>. To scan from code, read <skill:@r_masseater/h56m#scan-for-secrets>.

## 出典

- [the Betterleaks plugin](../../src/betterleaks.ts) and [the practices plugin](../../src/practices.ts)
- [recommended()](../../src/recommended.ts)
