---
name: configure-secret-rules
description: Use when deciding what the @r_masseater/h56m secret scanner reports, in the h56m key of vite.config.ts or in the config given to makeDetector. Covers extending the Betterleaks preset, turning off one of its rules, adding a rule for an in-house token format, excluding test fixtures or other paths, silencing one known false positive by its digest or an inline comment, and reading the H56mError an invalid config produces. For writing code that runs a scan, use scan-for-secrets.
---

# configure-secret-rules

Every setting is one `H56mConfig` object. The same object goes in the `h56m` key of `vite.config.ts`, where the tool that runs the scan (such as `vpa` of `@r_masseater/vite-plus-adopt`) reads it, or straight into `makeDetector(config)`. h56m itself does not read `vite.config.ts`; `import "@r_masseater/h56m/vite"` only adds the `h56m` key to the type of `defineConfig`.

The config is checked when the detector is built. A config that h56m cannot load makes `makeDetector` fail with `H56mError` before anything is scanned.

## Setup

```ts
import "@r_masseater/h56m/vite";
import { betterleaks } from "@r_masseater/h56m/presets";
import { defineConfig } from "vite-plus";

export default defineConfig({
  h56m: {
    extend: { path: betterleaks },
  },
});
```

h56m has no rules of its own, so `extend.path` is what makes it report anything. `betterleaks` is the absolute path of the default Betterleaks configuration that the package ships. `extend.path` also takes the absolute path of your own TOML file in the Betterleaks format, and that file may extend one more file; a third level fails with `config extension exceeds maximum depth of 2`.

## Core Patterns

### Decide where each change goes

| Goal                                                   | Setting                                                          |
| ------------------------------------------------------ | ---------------------------------------------------------------- |
| Stop one preset rule everywhere                        | `extend.disabledRules: ["rule-id"]`                              |
| Replace one preset rule with your version              | A rule in `rules` with the same `id`                             |
| Report a token format the preset does not know         | A new rule in `rules`                                            |
| Drop findings in some paths or on some lines           | `filter`                                                         |
| Drop one known value wherever it appears               | `ignoredSecrets: ["<digest>"]`                                   |
| Drop one occurrence where the file can carry a comment | `h56m:allow` (or `betterleaks:allow`) on the line of the finding |

Prefer the narrowest setting that removes the false positive. Turning off a rule to hide fixtures also hides real leaks of that kind everywhere else.

### Add a rule for an in-house token

```ts
import "@r_masseater/h56m/vite";
import { betterleaks } from "@r_masseater/h56m/presets";
import { defineConfig } from "vite-plus";

export default defineConfig({
  h56m: {
    extend: { path: betterleaks },
    rules: [
      {
        id: "acme-live-key",
        description: "Acme live API key",
        regex: String.raw`\b(acme_live_[A-Za-z0-9]{24})\b`,
        keywords: ["acme_live_"],
        confidence: "high",
      },
    ],
  },
});
```

- `regex` uses the Go RE2 syntax of Betterleaks. The reported `secret` is the capture group `valueGroup` names, otherwise the first non-empty capture group, otherwise the whole match. Write it with `String.raw` or double every backslash.
- `keywords` gate the rule: it runs only on text that contains one of them, compared without case. Use a literal part of what the regex matches. A rule without `keywords` runs on every text.
- `id` must be unique within `rules`. An `id` that the preset also has replaces the preset's rule.
- `path` alone (no `regex`) reports every file whose path matches, such as `\.p12$`. A rule needs a `regex` or a `path`.
- `filter` on a rule drops that rule's findings, such as `entropy(finding["secret"]) < 3.5`.
- `confidence` is `"low"`, `"medium"` (the default) or `"high"`. `specificity` lets a rule with a higher value hide a more generic rule that matches the same secret. `skipReport: true` keeps a rule only as a component of other rules.

### Exclude paths and lines with a filter

```ts
import "@r_masseater/h56m/vite";
import { betterleaks } from "@r_masseater/h56m/presets";
import { defineConfig } from "vite-plus";

export default defineConfig({
  h56m: {
    extend: { path: betterleaks },
    filter:
      'matchesAny(attributes["path"], [`^tests/fixtures/`]) || matchesAny(finding.line, [`\\bPUBLIC_DEMO_KEY = `])',
  },
});
```

`filter` is a Betterleaks expression evaluated for each finding; when it is true, the finding is dropped. It sees `attributes["path"]` (the path the scan gave), `finding["secret"]`, `finding.line` (the whole line), `finding["match"]` (the text the regex matched), `finding["rule_id"]` and `finding["captures"]["name"]` for named groups. Regular expressions go between backticks inside the expression. Useful functions are `matchesAny(text, [patterns])`, `containsAny(text, [words])`, `startsWithAny(text, [prefixes])`, `entropy(text)` and `len(value)`, combined with `||`, `&&` and `!`.

Your `filter` is joined to the preset's filter with `||`. It can drop more findings, never bring back one that the preset drops.

### Ignore one known value

Copy `digest` from the finding (it is also printed by runners such as `vpa`) into `ignoredSecrets`:

```ts
import "@r_masseater/h56m/vite";
import { betterleaks } from "@r_masseater/h56m/presets";
import { defineConfig } from "vite-plus";

export default defineConfig({
  h56m: {
    extend: { path: betterleaks },
    ignoredSecrets: ["87eade6498cc0be3207bf8dbb25e298cf66c568e42fc08e699c36d32faf58791"],
  },
});
```

The digest is the lowercase SHA-256 hex of the secret value, so the config holds no secret and the value is ignored in every file and commit. Never put the secret itself in the config.

When the file can carry a comment, `h56m:allow` or `betterleaks:allow` anywhere on the lines of the finding drops that one occurrence. A linter of the repository may forbid such comments; use `ignoredSecrets` or `filter` there.

## Common Mistakes

### HIGH: Listing `rules` without `extend`

Wrong:

```ts
const config = { rules: [acmeRule] };
```

Right:

```ts
const config = { extend: { path: betterleaks }, rules: [acmeRule] };
```

`rules` adds to the extended preset. Without `extend.path`, the detector runs your rules alone and stops reporting every token the preset knows. No error is raised.

### HIGH: Turning off a rule to hide fixtures

Wrong:

```ts
const config = { extend: { path: betterleaks, disabledRules: ["github-pat"] } };
```

Right:

```ts
const config = {
  extend: { path: betterleaks },
  filter: 'matchesAny(attributes["path"], [`^tests/fixtures/`])',
};
```

`disabledRules` removes the rule from every path, so a real GitHub token in `src/` is no longer reported as `github-pat`. The fixtures are not silenced either: with the specific rule gone, the low-confidence `generic-api-key` rule, which `github-pat` used to hide through its higher `specificity`, reports the same token.

### HIGH: A keyword that is not in the secret's text

Wrong:

```ts
const rule = {
  id: "acme",
  regex: String.raw`\b(acme_live_[A-Za-z0-9]{24})\b`,
  keywords: ["acme-live"],
};
```

Right:

```ts
const rule = {
  id: "acme",
  regex: String.raw`\b(acme_live_[A-Za-z0-9]{24})\b`,
  keywords: ["acme_live_"],
};
```

The rule only runs on text that contains a keyword. `acme-live` never appears in `acme_live_…`, so the rule loads without error and never reports.

### MEDIUM: Copying settings from gitleaks

`[allowlist]`, `[[allowlists]]`, `extend.useDefault` and other keys outside the Betterleaks format make `makeDetector` fail with `H56mError` (`invalid h56m config`, or `h56m has no built-in rules; extend a preset file with extend.path instead of useDefault`). Express allowlists as `filter`, and extend a preset by path. `tags`, `validate`, `analyze`, `revoke` and `tests` in a rule are accepted and ignored; h56m never sends a secret to a service to check it.

### MEDIUM: Single backslashes in a regex string

`"\b(acme_[0-9]{8})\b"` in a TypeScript string is a backspace character, not a word boundary, so the rule matches nothing. Use `String.raw` for `regex` and double the backslashes inside a `filter` string.

## Completion

The config is done when:

1. `makeDetector(config)` succeeds. An `H56mError` names the problem, such as `acme: invalid regex "("`, `duplicate rule ID "acme"` or `invalid h56m config`.
2. A scan of a sample that holds a token the preset knows, in a path you did not exclude, still reports it.
3. Each sample you meant to report (your own token format) is reported, and each sample you meant to silence (a fixture path, an ignored digest) is not.

To run such scans from code, read <skill:@r_masseater/h56m#scan-for-secrets>.

## 出典

- [H56mConfig and H56mRule](../../src/config/types.ts)
- [the vite.config.ts key](../../src/vite.ts)
- [the presets](../../src/presets/index.ts)
- [loading, extending and checking the config](../../native/core/src/detector/config.rs)
- [ignored digests and inline allow comments](../../native/core/src/detector/mod.rs)
- [the filter expressions](../../native/core/src/expr/mod.rs)
- [the README](../../README.md)
