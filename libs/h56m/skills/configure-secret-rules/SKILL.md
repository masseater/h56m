---
name: configure-secret-rules
description: Use when deciding what the @r_masseater/h56m secret scanner reports, in the h56m key of vite.config.ts. Covers turning on the Betterleaks rules with recommended() of @r_masseater/h56m-rules, turning off one of them, adding a rule for an in-house token format as a plugin, excluding test fixtures or other paths, silencing one known false positive by its digest or an inline comment, and reading the failure that an unknown rule id causes. For writing code that runs a scan, use scan-for-secrets.
---

# configure-secret-rules

The `h56m` key takes the five words of every vpa linter: `extends`, `plugins`, `rules`, `overrides` and `ignores`, and two settings of its own, `filter` and `ignoredSecrets`. h56m has no rules and none is on by default: a rule reports only after a function such as `recommended()` is in `extends`, or the rule is listed in `rules` as `"error"`. Run with no rule on, `h56m` fails with `有効なルールが 0 個`.

## Setup

```ts
import { h56m } from "@r_masseater/h56m";
import { recommended } from "@r_masseater/h56m-rules";
import { defineConfig } from "@r_masseater/vpa";

export default defineConfig({
  h56m: { extends: [recommended()] },
  run: { tasks: { h56m: h56m().task } },
});
```

`recommended()` adds the plugin `betterleaks` and turns every one of its rules on, as `betterleaks/<rule>` such as `betterleaks/github-pat`.

## Core Patterns

### Decide where each change goes

- Stop one rule everywhere: `rules: { "betterleaks/generic-api-key": "off" }`.
- Stop a rule in some paths: an entry of `overrides` with `files` and `rules`.
- Report a token format the rules do not know: a rule in your own plugin, turned on in `rules`.
- Drop findings in some paths or on some lines: `filter`.
- Skip files altogether: `ignores`.
- Drop one known value wherever it appears: `ignoredSecrets: ["<digest>"]`.
- Drop one occurrence where the file can carry a comment: `h56m:allow` (or `betterleaks:allow`) on the line of the finding.

Prefer the narrowest setting that removes the false positive. Turning off a rule to hide fixtures also hides real leaks of that kind everywhere else.

### Add a rule for an in-house token

```ts
import { definePlugin, defineRule } from "@r_masseater/h56m";

const acmeLiveKey = defineRule({
  meta: { description: "Acme live API key" },
  regex: String.raw`\b(acme_live_[A-Za-z0-9]{24})\b`,
  keywords: ["acme_live_"],
  confidence: "high",
});

export const local = definePlugin({ rules: { "acme-live-key": acmeLiveKey } });
```

```ts
import { local } from "./lint/secrets.ts";

export default defineConfig({
  h56m: {
    extends: [recommended()],
    plugins: { local },
    rules: { "local/acme-live-key": "error" },
  },
});
```

- `regex` uses the Go RE2 syntax of Betterleaks. The reported secret is the capture group `valueGroup` names, otherwise the first non-empty capture group, otherwise the whole match. Write it with `String.raw` or double every backslash.
- `keywords` gate the rule: it runs only on text that contains one of them, compared without case. Use a literal part of what the regex matches. A rule without `keywords` runs on every text.
- `path` alone, without `regex`, reports every file whose path matches, such as `\.p12$`. A rule needs a `regex` or a `path`.
- `filter` on a rule drops that rule's findings, such as `entropy(finding["secret"]) < 3.5`.
- `prefilter` on a rule skips a file for that rule before its regex runs, such as `attributes["path"] endsWith ".lock"`. It sees only the path. When it fails on a file, the rule runs there.
- `confidence` is `"low"`, `"medium"` (the default) or `"high"`. `specificity` lets a rule with a higher value hide a more generic rule that matches the same secret. `skipReport: true` keeps a rule only as a component of other rules.

### Report a value only when another one is near it

```ts
import { definePlugin, defineRule } from "@r_masseater/h56m";

const acmeAccount = defineRule({
  meta: { description: "Acme account id" },
  regex: String.raw`\bacme_account_[0-9]{8}\b`,
});

const acmeSecret = defineRule({
  meta: { description: "Acme secret near its account id" },
  regex: String.raw`\b(acme_secret_[A-Za-z0-9]{24})\b`,
  keywords: ["acme_secret_"],
  components: [{ rule: acmeAccount, within: "5L" }],
});

export const local = definePlugin({ rules: { "acme-secret": acmeSecret } });
```

- `components` lists the rules that must also match. A rule that is only a component needs no id in a plugin and is not reported on its own.
- `within` is how far the component may be. `5L` is lines, counted from the line of the match, so `1L` is that line alone and `5L` goes 4 lines up and down. `200C` is bytes from the start and the end of the match. Put `-` first for before the match or `+` for after it, and a comma between the two: `-2L,+10L`. With both units only the lines count. Without `within` the component may be anywhere in the file.
- `optional: true` reports the match without that component as well.

### Exclude paths and lines with a filter

```ts
export default defineConfig({
  h56m: {
    extends: [recommended()],
    filter:
      'matchesAny(attributes["path"], [`^tests/fixtures/`]) || matchesAny(finding.line, [`\\bPUBLIC_DEMO_KEY = `])',
  },
});
```

`filter` is a Betterleaks expression evaluated for each finding; when it is true, the finding is dropped. It sees `attributes["path"]` (empty for the message of a commit), `finding["secret"]`, `finding.line` (the whole line), `finding["match"]` (the text the regex matched), `finding["rule_id"]` and `finding["captures"]["name"]` for named groups. Regular expressions go between backticks inside the expression. Useful functions are `matchesAny(text, [patterns])`, `containsAny(text, [words])`, `startsWithAny(text, [prefixes])`, `entropy(text)` and `len(value)`, combined with `||`, `&&` and `!`.

h56m gives the answer Betterleaks gives, or refuses the expression when it loads the rules. It refuses what it does not support (`|`, `..`, `^`, `not in`, maps, `hasPrefix` and other functions), a comparison of a text with a number, and a value that can be missing, and the message names what to write, such as `x ?? y to give a value for nil`. A group that matched nothing is `""`. When an expression fails on one finding, such as `1 % 0`, the finding stays and a warning is logged.

The `filter` of the Betterleaks rules is part of each of their rules, so yours adds to it: it can drop more findings and never brings back one that they drop. To skip whole paths, `ignores` is cheaper than a filter.

### Ignore one known value

Copy the `sha256:` value that `h56m` prints in the message of the finding into `ignoredSecrets`:

```ts
export default defineConfig({
  h56m: {
    extends: [recommended()],
    ignoredSecrets: ["87eade6498cc0be3207bf8dbb25e298cf66c568e42fc08e699c36d32faf58791"],
  },
});
```

The digest is the lowercase SHA-256 hex of the secret value, or of the content of the file when a rule with `path` alone reports it, so the config holds no secret and the value is ignored in every file and commit. Write its 64 digits without `sha256:`; anything else is refused. Never put the secret itself in the config.

When the file can carry a comment, `h56m:allow` or `betterleaks:allow` anywhere on the lines of the finding drops that one occurrence. A linter of the repository may forbid such comments; use `ignoredSecrets` or `filter` there.

## Common Mistakes

### HIGH: Listing `rules` without `extends`

Wrong:

```ts
const settings = { plugins: { local }, rules: { "local/acme-live-key": "error" } };
```

Right:

```ts
const settings = {
  extends: [recommended()],
  plugins: { local },
  rules: { "local/acme-live-key": "error" },
};
```

Without `recommended()` the scanner runs your rule alone and stops reporting every token the Betterleaks rules know. Nothing says so.

### HIGH: Turning off a rule to hide fixtures

Wrong:

```ts
const settings = { extends: [recommended()], rules: { "betterleaks/github-pat": "off" } };
```

Right:

```ts
const settings = {
  extends: [recommended()],
  filter: 'matchesAny(attributes["path"], [`^tests/fixtures/`])',
};
```

Turning the rule off removes it from every path, so a real GitHub token in `src/` is no longer reported as `betterleaks/github-pat`. The fixtures are not silenced either: with the specific rule gone, the low-confidence `betterleaks/generic-api-key` rule, which `github-pat` used to hide through its higher `specificity`, reports the same token.

### HIGH: A keyword that is not in the secret's text

Wrong:

```ts
const rule = defineRule({
  meta: { description: "Acme live API key" },
  regex: String.raw`\b(acme_live_[A-Za-z0-9]{24})\b`,
  keywords: ["acme-live"],
});
```

Right:

```ts
const rule = defineRule({
  meta: { description: "Acme live API key" },
  regex: String.raw`\b(acme_live_[A-Za-z0-9]{24})\b`,
  keywords: ["acme_live_"],
});
```

The rule only runs on text that contains a keyword. `acme-live` never appears in `acme_live_…`, so the rule loads without error and never reports.

### MEDIUM: A rule id that no plugin has

`rules: { "local/acme": "error" }` fails before any file is read when `plugins` has no `local` with a rule `acme`. A `"warn"` entry fails too: a rule is `"error"` or `"off"`.

### MEDIUM: Single backslashes in a regex string

`"\b(acme_[0-9]{8})\b"` in a TypeScript string is a backspace character, not a word boundary, so the rule matches nothing. Use `String.raw` for `regex` and double the backslashes inside a `filter` string.

## Completion

The settings are done when:

1. `h56m` runs without an unknown rule id or a bad regex. A rule that the engine cannot compile fails with its message, such as `invalid regex "("`.
2. A file that holds a token the Betterleaks rules know, in a path you did not exclude, is still reported.
3. Each sample you meant to report (your own token format) is reported, and each sample you meant to silence (a fixture path, an ignored digest) is not.

To run such scans from code, read <skill:@r_masseater/h56m#scan-for-secrets>. To see which Betterleaks rule ids exist, read <skill:@r_masseater/h56m-rules#enable-betterleaks-rules>.

## 出典

- [the rule and the settings types](../../src/rule.ts)
- [the settings of the key](../../src/settings.ts)
- [how data rules reach the engine](../../src/engine.ts)
- [loading and checking the rules](../../native/core/src/detector/config.rs)
- [ignored digests and inline allow comments](../../native/core/src/detector/mod.rs)
- [the filter expressions](../../native/core/src/expr/mod.rs) and [what they accept](../../native/core/src/expr/check.rs)
