import { useState } from "react";
import { humanize } from "../../lib/errors";

/** A write-only secret: typed in, stored by the core, never read back. */
export function useTokenForm(
  store: (token: string) => Promise<unknown>,
  messages: { saved: string; cleared: string },
) {
  const [value, setValue] = useState("");
  const [message, setMessage] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [isBusy, setIsBusy] = useState(false);

  const submit = async (token: string) => {
    setIsBusy(true);
    setMessage(null);
    setError(null);
    try {
      await store(token);
      setValue("");
      setMessage(token.trim() ? messages.saved : messages.cleared);
    } catch (e) {
      setError(humanize(e));
    } finally {
      setIsBusy(false);
    }
  };

  return {
    value,
    message,
    error,
    isBusy,
    change: (next: string) => {
      setValue(next);
      setMessage(null);
      setError(null);
    },
    save: () => submit(value),
    clear: () => submit(""),
  };
}

export type TokenForm = ReturnType<typeof useTokenForm>;
