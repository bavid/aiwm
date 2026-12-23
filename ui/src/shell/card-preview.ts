import { createContext, useContext, useEffect } from "react";
import { ViewActiveContext } from "../lib/hooks";
import type { Model } from "../lib/ipc";

export type SetCardPreview = (model: Model | null) => void;

/** The model the card bar shows as "if you load this". The value and its
 *  setter are separate contexts, so a page that only sets it is not rendered
 *  again for every model the pointer passes. */
export const CardPreviewContext = createContext<Model | null>(null);
export const SetCardPreviewContext = createContext<SetCardPreview>(() => {});

/** Shows `model` on the card bar for as long as this page is on screen. */
export function useCardPreview(model: Model | null | undefined): void {
  const setPreview = useContext(SetCardPreviewContext);
  const isActive = useContext(ViewActiveContext);

  useEffect(() => {
    if (!isActive || !model) return;
    setPreview(model);
    return () => setPreview(null);
  }, [isActive, model, setPreview]);
}
