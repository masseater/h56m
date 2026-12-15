/** @hime5 h56m.test.skill-tasks.branch-history */
const BRANCH_HISTORY = { type: "history", bases: ["origin/main", "main"], head: "HEAD" } as const;

/** @hime5 h56m.test.skill-tasks.scan-for-secrets-solutions */
export const SCAN_FOR_SECRETS_SOLUTIONS = {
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

/** @hime5 h56m.test.skill-tasks.configure-secret-rules-solutions */
export const CONFIGURE_SECRET_RULES_SOLUTIONS = {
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
