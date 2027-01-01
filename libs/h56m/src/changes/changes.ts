import { Array as Arr, Effect, Option, Schema } from "effect";

import type { H56mError } from "#/errors.ts";
import { askNative, callNative } from "#/native.ts";
import type { NativeChanges } from "#/native.ts";

/** @hime5 h56m.changes.git-source */
export type GitSource =
  | { readonly type: "history"; readonly base?: string; readonly head: string }
  | { readonly type: "staged" };

/** @hime5 h56m.changes.git-scan */
interface GitScan {
  readonly root: string;
  readonly source: GitSource;
}

/** @hime5 h56m.changes.lines */
const LinesSchema = Schema.Tuple([Schema.Int, Schema.Int]);

/** @hime5 h56m.changes.changed-text */
const ChangedTextSchema = Schema.Struct({
  path: Schema.String,
  text: Schema.String,
  added: Schema.Array(LinesSchema),
  commit: Schema.optionalKey(Schema.String),
});

export type ChangedText = typeof ChangedTextSchema.Type;

/** @hime5 h56m.changes.message */
const MessageSchema = Schema.Struct({ commit: Schema.String, text: Schema.String });

export type Message = typeof MessageSchema.Type;

/**
 * @hime5 h56m.changes.changes
 * @internal
 */
export interface Changes {
  readonly handle: NativeChanges;
  readonly paths: readonly string[];
  readonly commits: Option.Option<number>;
  readonly texts: (paths: readonly string[]) => Effect.Effect<readonly ChangedText[], H56mError>;
  readonly messages: Effect.Effect<readonly Message[], H56mError>;
}

const readerOf = (handle: NativeChanges): Changes => ({
  handle,
  paths: handle.paths(),
  commits: Option.fromNullOr(handle.commits()),
  texts: (paths) =>
    askNative({
      name: "h56m.texts",
      files: Arr.length(paths),
      call: () => handle.texts({ paths }),
      answer: Schema.Array(ChangedTextSchema),
    }).pipe(Effect.withSpan("h56m.texts")),
  messages: askNative({
    name: "h56m.messages",
    call: () => handle.messages(),
    answer: Schema.Array(MessageSchema),
  }).pipe(Effect.withSpan("h56m.messages")),
});

/** @internal */
export const changesOf = ({ root, source }: GitScan): Effect.Effect<Changes, H56mError> =>
  callNative({
    name: "h56m.git",
    call: (addon) => new addon.GitChanges({ root, source }),
  }).pipe(
    Effect.map(readerOf),
    Effect.withSpan("h56m.changes", { attributes: { "h56m.source": source.type } }),
  );
