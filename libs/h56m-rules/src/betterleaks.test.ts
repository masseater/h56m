import { layer as nodeServicesLayer } from "@effect/platform-node/NodeServices";
import { layer } from "@effect/vitest";
import { Array as Arr, Effect, FileSystem, Path, Schema, String as Str, pipe } from "effect";
import { parse } from "smol-toml";
import { expect } from "vite-plus/test";

import betterleaksData from "./upstream/betterleaks.json" with { type: "json" };

/** @hime5 h56m-rules.test.betterleaks.empty */
const EMPTY = "";

/** @hime5 h56m-rules.test.betterleaks.nothing */
const NOTHING = 0;

/** @hime5 h56m-rules.test.betterleaks.component */
const ComponentSchema = Schema.Struct({
  id: Schema.String,
  within: Schema.optionalKey(Schema.String),
  optional: Schema.optionalKey(Schema.Boolean),
});

/** @hime5 h56m-rules.test.betterleaks.components */
const ComponentsSchema = Schema.Array(ComponentSchema).pipe(Schema.optionalKey);

/** @hime5 h56m-rules.test.betterleaks.rule */
const RuleSchema = Schema.Struct({
  id: Schema.String,
  description: Schema.String,
  regex: Schema.optionalKey(Schema.String),
  path: Schema.optionalKey(Schema.String),
  keywords: Schema.Array(Schema.String).pipe(Schema.optionalKey),
  filter: Schema.optionalKey(Schema.String),
  skipReport: Schema.optionalKey(Schema.Boolean),
  specificity: Schema.optionalKey(Schema.Finite),
  valueGroup: Schema.optionalKey(Schema.Finite),
  confidence: Schema.optionalKey(Schema.String),
  components: ComponentsSchema,
});

/** @hime5 h56m-rules.test.betterleaks.source */
const SourceSchema = Schema.Struct({
  prefilter: Schema.String,
  filter: Schema.String,
  rules: Schema.Array(RuleSchema),
});

type Declared = typeof RuleSchema.Type;

/** @hime5 h56m-rules.test.betterleaks.normalized */
interface Normalized {
  readonly id: string;
  readonly description: string;
  readonly regex: string;
  readonly path: string;
  readonly keywords: readonly string[];
  readonly filter: string;
  readonly skipReport: boolean;
  readonly specificity: number;
  readonly valueGroup: number;
  readonly confidence: string;
  readonly components: readonly {
    readonly id: string;
    readonly within: string;
    readonly optional: boolean;
  }[];
}

const normalized = (rule: Declared): Normalized => ({
  id: rule.id,
  description: rule.description,
  regex: rule.regex ?? EMPTY,
  path: rule.path ?? EMPTY,
  keywords: rule.keywords ?? [],
  filter: Str.trim(rule.filter ?? EMPTY),
  skipReport: rule.skipReport ?? false,
  specificity: rule.specificity ?? NOTHING,
  valueGroup: rule.valueGroup ?? NOTHING,
  confidence: rule.confidence ?? EMPTY,
  components: pipe(
    rule.components ?? [],
    Arr.map(({ id, within, optional }) => ({
      id,
      within: within ?? EMPTY,
      optional: optional ?? false,
    })),
  ),
});

/** @hime5 h56m-rules.test.betterleaks.matches-upstream */
const matchesUpstream = Effect.gen(function* matchesUpstream() {
  const fileSystem = yield* FileSystem.FileSystem;
  const path = yield* Path.Path;
  const source = path.join(import.meta.dirname, "upstream", "betterleaks.toml");
  const text = yield* fileSystem.readFileString(source);
  const upstream = yield* Schema.decodeUnknownEffect(SourceSchema)(parse(text));

  expect(betterleaksData).toStrictEqual({
    prefilter: Str.trim(upstream.prefilter),
    filter: Str.trim(upstream.filter),
    rules: pipe(upstream.rules, Arr.map(normalized)),
  });
});

layer(nodeServicesLayer)("betterleaks rules", (it) => {
  it.effect("are the rules of the upstream file", () => matchesUpstream);
});
