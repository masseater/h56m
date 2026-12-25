import type { defineTool } from "@r_masseater/vpa";
import type { Effect, Scope } from "effect";

type ToolServices = Effect.Services<
  ReturnType<NonNullable<Parameters<typeof defineTool>[0]["check"]>>
>;

/**
 * @internal
 * @hime5 h56m.test.repository.fixture-services
 */
export type FixtureServices = ToolServices | Scope.Scope;

/** @hime5 h56m.test.repository.files */
export type Files = Readonly<Record<string, string>>;

/** @hime5 h56m.test.repository.prefix */
const PREFIX = "ghp";

/** @hime5 h56m.test.repository.token */
export const TOKEN = `${PREFIX}_4Fq8sLm2Zt9Wn6Rb1Yc3Xv7Hk5Pd0Ja8Qe2T`;

/** @hime5 h56m.test.repository.leak */
export const LEAK = `export const token = "${TOKEN}";\n`;

/** @hime5 h56m.test.repository.identity */
export const IDENTITY = [
  "-c",
  "user.name=h56m",
  "-c",
  "user.email=h56m@example.invalid",
  "-c",
  "commit.gpgsign=false",
];
