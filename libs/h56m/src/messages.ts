import { checkNative } from "@r_masseater/vpa-lintframe/addon";
import { Array as Arr, Effect, Struct } from "effect";

import type { Message } from "#/changes.ts";
import { shortCommit } from "#/lint.ts";
import type { Place } from "#/lint.ts";

/** @hime5 h56m.messages.no-path */
const NO_PATH = "";

const placeOf = ({ commit }: Message): string => `コミット ${shortCommit(commit)} の文`;

/** @internal */
export const messagesIn = (root: string, messages: readonly Message[]): Place => ({
  secrets: (detector) =>
    Effect.forEach(
      messages,
      (message) =>
        detector
          .scanText({ path: NO_PATH, text: message.text })
          .pipe(Effect.map(Arr.map((secret) => ({ ...secret, path: placeOf(message) })))),
      { concurrency: 1 },
    ).pipe(Effect.map(Arr.flatten)),
  native: (rules) =>
    Effect.forEach(
      messages,
      (message) =>
        checkNative({ root, files: [{ path: NO_PATH, text: message.text }], read: {} })(rules).pipe(
          Effect.map(Arr.filter(({ file }) => file === NO_PATH)),
          Effect.map(
            Arr.map((finding) => ({ ...Struct.omit(finding, ["fix"]), file: placeOf(message) })),
          ),
        ),
      { concurrency: 1 },
    ).pipe(Effect.map(Arr.flatten)),
});
