import { useCallback, useRef, useState, type ReactNode } from "react";
import { humanize } from "../lib/errors";
import { ConfirmContext, type ConfirmRequest } from "../lib/use-confirm";
import { ConfirmDialog } from "./ConfirmDialog";

/** Renders the one dialog behind `useConfirm()`. */
export function ConfirmProvider({ children }: { children: ReactNode }) {
  // Kept after closing, so the text does not vanish while the dialog closes.
  const [request, setRequest] = useState<ConfirmRequest | null>(null);
  const [isOpen, setIsOpen] = useState(false);
  const [isBusy, setIsBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const settle = useRef<(confirmed: boolean) => void>(() => {});

  const confirm = useCallback((next: ConfirmRequest) => {
    settle.current(false);
    setRequest(next);
    setError(null);
    setIsOpen(true);
    return new Promise<boolean>((resolve) => {
      settle.current = resolve;
    });
  }, []);

  const close = (confirmed: boolean) => {
    setIsOpen(false);
    settle.current(confirmed);
  };

  const run = async () => {
    setIsBusy(true);
    setError(null);
    try {
      await request?.action?.();
      close(true);
    } catch (e) {
      setError(humanize(e));
    } finally {
      setIsBusy(false);
    }
  };

  return (
    <ConfirmContext value={confirm}>
      {children}
      <ConfirmDialog
        isOpen={isOpen}
        title={request?.title ?? ""}
        confirmLabel={request?.confirmLabel ?? ""}
        tone={request?.tone}
        isBusy={isBusy}
        error={error}
        onConfirm={() => void run()}
        onCancel={() => close(false)}
      >
        {request?.body}
      </ConfirmDialog>
    </ConfirmContext>
  );
}
