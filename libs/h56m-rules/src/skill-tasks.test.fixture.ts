/** @hime5 h56m-rules.test.skill-tasks.branch-history */
const BRANCH_HISTORY = { type: "history", bases: ["origin/main", "main"], head: "HEAD" } as const;

/** @hime5 h56m-rules.test.skill-tasks.scan-for-secrets-solutions */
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

/** @hime5 h56m-rules.test.skill-tasks.acme-rule */
const ACME_RULE = {
  meta: { description: "Acme live API key" },
  regex: "(acme_live_[A-Za-z0-9]{24})",
  keywords: ["acme_live_"],
  confidence: "high",
} as const;

/** @hime5 h56m-rules.test.skill-tasks.fixtures-filter */
const FIXTURES_FILTER = 'matchesAny(attributes["path"], [`^tests/fixtures/`])';

/** @hime5 h56m-rules.test.skill-tasks.configure-secret-rules-solutions */
export const CONFIGURE_SECRET_RULES_SOLUTIONS = {
  correct: {
    preset: true,
    off: [],
    filter: FIXTURES_FILTER,
    rules: { "acme-live-key": ACME_RULE },
  },
  rulesWithoutPreset: {
    preset: false,
    off: [],
    filter: FIXTURES_FILTER,
    rules: { "acme-live-key": ACME_RULE },
  },
  disabledRule: {
    preset: true,
    off: ["betterleaks/github-pat"],
    filter: "",
    rules: { "acme-live-key": ACME_RULE },
  },
  missingKeyword: {
    preset: true,
    off: [],
    filter: FIXTURES_FILTER,
    rules: { "acme-live-key": { ...ACME_RULE, keywords: ["acme-live"] } },
  },
  untouched: { preset: true, off: [], filter: "", rules: {} },
} as const;
