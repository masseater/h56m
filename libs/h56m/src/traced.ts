import { traceparent } from "@r_masseater/vpa-lintframe/addon";
import { Effect, Option } from "effect";

type Traced<Input> = Input | (Input & { readonly traceparent: string });

/** @internal */
export const withParent = <Input extends object>(input: Input): Effect.Effect<Traced<Input>> =>
  traceparent.pipe(
    Effect.map(
      Option.match({
        onNone: (): Traced<Input> => input,
        onSome: (value): Traced<Input> => ({ ...input, traceparent: value }),
      }),
    ),
  );
