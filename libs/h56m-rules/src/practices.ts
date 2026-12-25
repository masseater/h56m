import type { definePlugin } from "@r_masseater/h56m";

/** @hime5 h56m-rules.practices.above-generic-rules */
const ABOVE_GENERIC_RULES = -60;

/** @hime5 h56m-rules.practices.character */
const CHARACTER = String.raw`[\w~+/.=-]`;

/** @hime5 h56m-rules.practices.last-character */
const LAST_CHARACTER = String.raw`[\w~+/=-]`;

/** @hime5 h56m-rules.practices.cut */
const CUT = String.raw`(?:\.\.|\.?…)`;

/** @hime5 h56m-rules.practices.is-sample */
const IS_SAMPLE = `entropy(finding["secret"]) < 3.0
|| tokenRatio(finding["secret"]) >= 2.5
|| matchesAny(finding["match"], [\`${CUT}${CHARACTER}*$\`])`;

/** @hime5 h56m-rules.practices.labels */
const LABELS = String.raw`(?:トークン|パスワード|シークレット|(?:公開)?鍵|(?:(?i:API)|アクセス|シークレット)[ \x{3000}]*キー)`;

/** @hime5 h56m-rules.practices.plugin */
const PRACTICES: ReturnType<typeof definePlugin> = {
  rules: {
    "authorization-header": {
      meta: {
        description:
          "Found a credential in an Authorization header, which opens the service to anyone who reads it.",
      },
      regex: String.raw`(?i)authorization["'\x60\\]*\]?[ \t]*[:=,]\s*["'\x60\\]*[a-z-]+[ \t]+(${CHARACTER}{19,}${LAST_CHARACTER})${CUT}?`,
      keywords: ["authorization"],
      filter: IS_SAMPLE,
      specificity: ABOVE_GENERIC_RULES,
    },
    "japanese-label": {
      meta: {
        description:
          "Found a key or a password after a Japanese label such as トークン or パスワード, which opens the service to anyone who reads it.",
      },
      regex: String.raw`${LABELS}[\s\x{3000}"'\x60*」\\]*[:：=][\s\x{3000}"'\x60*「\\]*([\w+=-]${CHARACTER}{14,}${LAST_CHARACTER})${CUT}?`,
      keywords: ["トークン", "パスワード", "シークレット", "鍵", "キー"],
      filter: `${IS_SAMPLE}
|| finding["match"] startsWith "公開鍵"`,
      specificity: ABOVE_GENERIC_RULES,
    },
  },
};

export const practices = (): typeof PRACTICES => PRACTICES;
