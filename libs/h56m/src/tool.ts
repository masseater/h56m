import type { defineTool, installAll, mergeOutcomes } from "@r_masseater/vpa";
import type { Effect } from "effect";

type Check<Given> = NonNullable<Parameters<typeof defineTool<string, Given, unknown>>[0]["check"]>;

/** @internal */
export type Outcome = ReturnType<typeof mergeOutcomes>;

/** @internal */
export type Finding = Outcome["findings"][number];

/** @internal */
export type ToolError = Effect.Error<typeof installAll>;

/**
 * @hime5 h56m.tool.services
 * @internal
 */
export type ToolServices = Effect.Services<ReturnType<Check<unknown>>>;

/** @internal */
export type ToolContext<Given> = Parameters<Check<Given>>[0];
