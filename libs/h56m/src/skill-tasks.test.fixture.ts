/** @hime5 h56m.test.skill-tasks.block-pushed-secrets-task */
export const BLOCK_PUSHED_SECRETS_TASK = `Our pre-push hook should stop a push when the commits of the current branch add a token or key.
Export pushedSecrets(root) from a module, written with @r_masseater/h56m.
It takes the root of a Git repository whose default branch is main and returns, as an Effect, what the commits on HEAD add on top of main, using the default Betterleaks rules.
Secrets that are already on main must not be reported: the hook only judges what the push adds.
The repository may have no origin remote.`;

/** @hime5 h56m.test.skill-tasks.branch-history */
const BRANCH_HISTORY = { type: "history", bases: ["origin/main", "main"], head: "HEAD" } as const;

/** @hime5 h56m.test.skill-tasks.pushed-secrets-solutions */
export const PUSHED_SECRETS_SOLUTIONS = {
  correct: { preset: true, source: BRANCH_HISTORY },
  withoutPreset: { preset: false, source: BRANCH_HISTORY },
  unresolvedBase: {
    preset: true,
    source: { type: "history", bases: ["origin/main"], head: "HEAD" },
  },
  wholeTree: {
    preset: true,
    source: { type: "snapshot", revision: "HEAD" },
  },
} as const;

/** @hime5 h56m.test.skill-tasks.tune-secret-rules-task */
export const TUNE_SECRET_RULES_TASK = `The repository scans for secrets with @r_masseater/h56m and the default Betterleaks rules.
Export config, an H56mConfig, from a module so that:
- Fake GitHub tokens in files under tests/fixtures/ are no longer reported.
- A real GitHub token anywhere else, such as src/, is still reported.
- Our own live API keys, acme_live_ followed by 24 letters or digits, are reported under the rule ID acme-live-key in the files that are not fixtures.
- Everything else the default rules report keeps being reported.`;

/** @hime5 h56m.test.skill-tasks.acme-rule */
const ACME_RULE = {
  id: "acme-live-key",
  description: "Acme live API key",
  regex: "(acme_live_[A-Za-z0-9]{24})",
  keywords: ["acme_live_"],
  confidence: "high",
} as const;

/** @hime5 h56m.test.skill-tasks.fixtures-filter */
const FIXTURES_FILTER = 'matchesAny(attributes["path"], [`^tests/fixtures/`])';

/** @hime5 h56m.test.skill-tasks.tune-secret-rules-solutions */
export const TUNE_SECRET_RULES_SOLUTIONS = {
  correct: { preset: true, disabledRules: [], filter: FIXTURES_FILTER, rules: [ACME_RULE] },
  rulesWithoutPreset: {
    preset: false,
    disabledRules: [],
    filter: FIXTURES_FILTER,
    rules: [ACME_RULE],
  },
  disabledRule: { preset: true, disabledRules: ["github-pat"], filter: "", rules: [ACME_RULE] },
  missingKeyword: {
    preset: true,
    disabledRules: [],
    filter: FIXTURES_FILTER,
    rules: [{ ...ACME_RULE, keywords: ["acme-live"] }],
  },
  untouched: { preset: true, disabledRules: [], filter: "", rules: [] },
} as const;
