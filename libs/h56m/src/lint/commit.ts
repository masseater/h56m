import { Option, String as Str, pipe } from "effect";

/** @hime5 h56m.commit.short-commit */
const SHORT_COMMIT = 12;

/** @internal */
export const shortCommit: (commit: string) => string = Str.takeLeft(SHORT_COMMIT);

/** @internal */
export const inCommit = (message: string, commit: string | undefined): string =>
  pipe(
    Option.fromNullishOr(commit),
    Option.map((id) => `${message} (commit ${shortCommit(id)})`),
    Option.getOrElse(() => message),
  );
