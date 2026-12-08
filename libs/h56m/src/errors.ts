import { Schema } from "effect";

/** Base for the error h56m raises when a scan fails. */
const taggedError = Schema.TaggedError;

export class H56mError extends taggedError<H56mError, { readonly brand: unique symbol }>()(
  "H56mError",
  { message: Schema.String },
) {}

/** Turns a failure of the native scanner into an h56m error with a message. */
export const failedWith =
  (message: string) =>
  (cause: unknown): H56mError =>
    H56mError.make({ message: `${message}: ${String(cause)}` });
