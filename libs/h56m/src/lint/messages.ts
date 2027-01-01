import { checkNative } from "@r_masseater/vpa-lintframe/addon";
import { Array as Arr, Effect, Struct, pipe } from "effect";

import type { Message } from "#/changes/index.ts";

import { shortCommit } from "./commit.ts";
import { lintAt } from "./lint.ts";
import type { Lint } from "./lint.ts";
import type { Place } from "./place.ts";

/** @hime5 h56m.messages.no-path */
const NO_PATH = "";

const placeOf = ({ commit }: Message): string => `コミット ${shortCommit(commit)} の文`;

const messagesIn = (root: string, messages: readonly Message[]): Place => ({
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
          Effect.map(({ findings }) =>
            pipe(
              findings,
              Arr.filter(({ file }) => file === NO_PATH),
              Arr.map((finding) => ({ ...Struct.omit(finding, ["fix"]), file: placeOf(message) })),
            ),
          ),
        ),
      { concurrency: 1 },
    ).pipe(Effect.map((found) => ({ findings: Arr.flatten(found) }))),
});

/** @internal */
export const lintMessages = (root: string, messages: readonly Message[]): Lint =>
  lintAt(messagesIn(root, messages));
