import { callAddon } from "@r_masseater/vpa-lintframe/addon";
import { Array as Arr, Effect, Schema } from "effect";

import { failedWith } from "#/errors.ts";
import type { H56mError } from "#/errors.ts";
import type { GitSource } from "#/finding.ts";
import { native } from "#/native.ts";
import type { NativeChanges } from "#/native.ts";
import { withParent } from "#/traced.ts";

/** @hime5 h56m.changes.git-scan */
interface GitScan {
  readonly root: string;
  readonly source: GitSource;
}

/** @hime5 h56m.changes.whole-repository */
const WHOLE_REPOSITORY = 0;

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

const decodeTexts = Schema.decodeUnknownEffect(Schema.Array(ChangedTextSchema));

const decodeMessages = Schema.decodeUnknownEffect(Schema.Array(MessageSchema));

/** @internal */
export const changesOf = ({ root, source }: GitScan): Effect.Effect<NativeChanges, H56mError> =>
  withParent({ root, source }).pipe(
    Effect.flatMap((input) =>
      callAddon({
        addon: native,
        name: "h56m.git",
        files: WHOLE_REPOSITORY,
        call: (addon) => new addon.GitChanges(input),
        failWith: failedWith,
      }),
    ),
    Effect.withSpan("h56m.changes", { attributes: { "h56m.source": source.type } }),
  );

/** @internal */
export const textsOf = (
  changes: NativeChanges,
  paths: readonly string[],
): Effect.Effect<readonly ChangedText[], H56mError> =>
  withParent({ paths }).pipe(
    Effect.flatMap((input) =>
      callAddon({
        addon: native,
        name: "h56m.texts",
        files: Arr.length(paths),
        call: () => changes.texts(input),
        failWith: failedWith,
      }),
    ),
    Effect.flatMap((texts) =>
      decodeTexts(texts).pipe(Effect.mapError(failedWith("h56m returned an unknown shape"))),
    ),
    Effect.withSpan("h56m.texts"),
  );

/** @internal */
export const messagesOf = (changes: NativeChanges): Effect.Effect<readonly Message[], H56mError> =>
  withParent({}).pipe(
    Effect.flatMap((input) =>
      callAddon({
        addon: native,
        name: "h56m.messages",
        files: WHOLE_REPOSITORY,
        call: () => changes.messages(input),
        failWith: failedWith,
      }),
    ),
    Effect.flatMap((messages) =>
      decodeMessages(messages).pipe(Effect.mapError(failedWith("h56m returned an unknown shape"))),
    ),
    Effect.withSpan("h56m.messages"),
  );
