import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import { resolve } from "@r_masseater/h56m";
import { makeDetector } from "@r_masseater/h56m/detector";
import { Array as Arr, Effect, Record as Rec, Redacted, pipe } from "effect";
import { expect } from "vite-plus/test";

import { recommended } from "./index.ts";

/** @hime5 h56m-rules.test.practices.timeout */
const TIMEOUT = 120_000;

/** @hime5 h56m-rules.test.practices.file */
const FILE = "notes.md";

/** @hime5 h56m-rules.test.practices.key */
const KEY = Arr.join(["q8Zt3vWx9LmN", "2pRs7KdYb4Hc", "6JfGa5TuEo1C"], "");

/** @hime5 h56m-rules.test.practices.hex-key */
const HEX_KEY = Arr.join(["9f3a61c7", "e05b28d4", "7ac61f93", "b8d2054e"], "");

/** @hime5 h56m-rules.test.practices.github-token */
const GITHUB_TOKEN = Arr.join(["ghp", "4Fq8sLm2Zt9Wn6Rb1Yc3Xv7Hk5Pd0Ja8Qe2T"], "_");

/** @hime5 h56m-rules.test.practices.header */
const HEADER = "practices/authorization-header";

/** @hime5 h56m-rules.test.practices.label */
const LABEL = "practices/japanese-label";

/** @hime5 h56m-rules.test.practices.place */
interface Place {
  readonly rule: string;
  readonly text: (key: string) => string;
}

/** @hime5 h56m-rules.test.practices.places */
const PLACES: Readonly<Record<string, Place>> = {
  "a header of fetch": {
    rule: HEADER,
    text: (key) => `headers: { Authorization: "Bearer ${key}" },\n`,
  },
  "a header set by a call": {
    rule: HEADER,
    text: (key) => `headers.set("Authorization", 'Bot ${key}');\n`,
  },
  "a header set by its name": {
    rule: HEADER,
    text: (key) => `headers["authorization"] = "token ${key}";\n`,
  },
  "a value that the formatter put on the next line": {
    rule: HEADER,
    text: (key) => `Authorization:\n    "Basic ${key}",\n`,
  },
  "a header in a JSON string": {
    rule: HEADER,
    text: (key) => `"{\\"Authorization\\": \\"Bearer ${key}\\"}"\n`,
  },
  "an HTTP request": {
    rule: HEADER,
    text: (key) => `GET / HTTP/1.1\r\nAuthorization: Bearer ${key}\r\n`,
  },
  "a header that ends a sentence": {
    rule: HEADER,
    text: (key) => `Send Authorization: Bearer ${key}.\n`,
  },
  "a header of curl": {
    rule: "betterleaks/curl-auth-header",
    text: (key) => `curl -H "Authorization: Bearer ${key}" https://example.com\n`,
  },
  "a token label": { rule: LABEL, text: (key) => `トークン: ${key}\n` },
  "an API key label": { rule: LABEL, text: (key) => `- **API キー**：\`${key}\`\n` },
  "an access key label": { rule: LABEL, text: (key) => `アクセスキー：「${key}」\n` },
  "a secret key label": { rule: LABEL, text: (key) => `シークレットキー: ${key}\n` },
  "a password label": { rule: LABEL, text: (key) => `パスワード=${key}\n` },
  "a private key label": { rule: LABEL, text: (key) => `{ "秘密鍵": "${key}" }\n` },
  "a secret label before a code block": {
    rule: LABEL,
    text: (key) => `シークレット:\n\n\`\`\`\n${key}\n\`\`\`\n`,
  },
  "a key label that ends a sentence": { rule: LABEL, text: (key) => `鍵: ${key}.\n` },
  "an English label": {
    rule: "betterleaks/generic-api-key",
    text: (key) => `token: ${key}\n`,
  },
};

/** @hime5 h56m-rules.test.practices.silent */
const SILENT: readonly string[] = [
  `headers: { Authorization: \`Bearer \${token}\` },\n`,
  'headers: { Authorization: "Bearer " + process.env.CLOUDFLARE_API_TOKEN },\n',
  "Authorization: Bearer <token>\n",
  "Authorization: Bearer $CLOUDFLARE_API_TOKEN\n",
  `Authorization: Bearer \${{ secrets.CLOUDFLARE_API_TOKEN }}\n`,
  "Authorization: Bearer process.env.CLOUDFLARE_API_TOKEN\n",
  "Authorization: Bearer YOUR_ACCESS_TOKEN_1234\n",
  "Authorization: Bearer test-token-1234567890\n",
  "Authorization: Bearer 00000000-0000-0000-0000-000000000000\n",
  `Authorization: Bearer ${KEY}...\n`,
  `Authorization: Bearer ${KEY}…\n`,
  "authorization, use CreateVpcPeeringConnection to connect\n",
  "トークン: <token>\n",
  `トークン: \${{ secrets.CLOUDFLARE_API_TOKEN }}\n`,
  "シークレット: `R2_ACCESS_KEY_ID`\n",
  "秘密鍵: ~/.ssh/id_ed25519\n",
  `公開鍵: ${KEY}\n`,
  `トークン: ${KEY}…\n`,
];

/** @hime5 h56m-rules.test.practices.detector */
const detector = resolve({ root: "", settings: recommended(), file: FILE }).pipe(
  Effect.flatMap((active) =>
    makeDetector({
      rules: pipe(
        active,
        Arr.map(({ id, rule }) => ({ id, rule })),
      ),
    }),
  ),
);

const reportedIn = Effect.fn(function* reportedIn(text: string) {
  const { scanText } = yield* detector;
  const found = yield* scanText({ path: FILE, text });
  return pipe(
    found,
    Arr.map(({ rule, secret }) => [rule, Redacted.value(secret)]),
  );
});

const reportsOnce = Effect.fn(function* reportsOnce([, { rule, text }]: readonly [string, Place]) {
  for (const key of [KEY, HEX_KEY]) {
    const reported = yield* reportedIn(text(key));

    expect(reported).toStrictEqual([[rule, key]]);
  }
});

const staysSilent = Effect.fn(function* staysSilent(text: string) {
  const reported = yield* reportedIn(text);

  expect(reported).toStrictEqual([]);
});

/** @hime5 h56m-rules.test.practices.leaves-known-tokens */
const leavesKnownTokens = Effect.gen(function* leavesKnownTokens() {
  for (const label of ["Authorization: Bearer", "API キー:"]) {
    const reported = yield* reportedIn(`${label} ${GITHUB_TOKEN}\n`);

    expect(reported).toStrictEqual([["betterleaks/github-pat", GITHUB_TOKEN]]);
  }
});

layer(nodeServicesLayer)("practices rules", (it) => {
  it.effect.each(Rec.toEntries(PLACES))("report a key once in %s", reportsOnce, TIMEOUT);

  it.effect.each(SILENT)("stay silent on %j", staysSilent, TIMEOUT);

  it.effect(
    "leave a token that a Betterleaks rule knows to that rule",
    () => leavesKnownTokens,
    TIMEOUT,
  );
});
