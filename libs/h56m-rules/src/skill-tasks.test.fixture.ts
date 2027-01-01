/** @hime5 h56m-rules.test.skill-tasks.fixtures-filter */
const FIXTURES_FILTER = 'matchesAny(attributes["path"], [`^tests/fixtures/`])';

/** @hime5 h56m-rules.test.skill-tasks.fixtures */
const FIXTURES = ["tests/fixtures/**"] as const;

/** @hime5 h56m-rules.test.skill-tasks.acme-rule */
const ACME_RULE = {
  meta: { description: "Acme live API key" },
  regex: "(acme_live_[A-Za-z0-9]{24})",
  keywords: ["acme_live_"],
  confidence: "high",
} as const;

/** @hime5 h56m-rules.test.skill-tasks.acme-settings */
const ACME_SETTINGS = {
  plugins: { local: { rules: { "acme-live-key": ACME_RULE } } },
  rules: { "local/acme-live-key": "error" },
} as const;

/** @hime5 h56m-rules.test.skill-tasks.configure-secret-rules-solutions */
export const CONFIGURE_SECRET_RULES_SOLUTIONS = {
  filter: { ...ACME_SETTINGS, filter: FIXTURES_FILTER },
  ignores: { ...ACME_SETTINGS, ignores: FIXTURES },
  overrides: {
    ...ACME_SETTINGS,
    overrides: [
      {
        files: FIXTURES,
        rules: { "betterleaks/github-pat": "off", "betterleaks/generic-api-key": "off" },
      },
    ],
  },
  disabledRule: {
    ...ACME_SETTINGS,
    rules: { ...ACME_SETTINGS.rules, "betterleaks/github-pat": "off" },
  },
  missingKeyword: {
    ...ACME_SETTINGS,
    filter: FIXTURES_FILTER,
    plugins: {
      local: { rules: { "acme-live-key": { ...ACME_RULE, keywords: ["acme-live"] } } },
    },
  },
} as const;
