import { createContext, useContext, type ReactNode } from "react";

export type ConfirmRequest = {
  title: string;
  body: ReactNode;
  confirmLabel: string;
  tone?: "danger" | "default";
  /** Runs while the dialog is still open: it shows progress, and a failure
   *  is reported right there, with the button ready for another try. */
  action?: () => Promise<unknown>;
};

export type Confirm = (request: ConfirmRequest) => Promise<boolean>;

export const ConfirmContext = createContext<Confirm | null>(null);

/** Asks before doing something. Resolves to `true` once confirmed (and the
 *  `action`, if any, has succeeded), to `false` when cancelled. */
export function useConfirm(): Confirm {
  const confirm = useContext(ConfirmContext);
  if (!confirm) throw new Error("useConfirm needs a <ConfirmProvider> above it");
  return confirm;
}
