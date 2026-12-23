import { useState, type ReactNode } from "react";
import type { Model } from "../lib/ipc";
import { CardPreviewContext, SetCardPreviewContext } from "./card-preview";

export function CardPreviewProvider({ children }: { children: ReactNode }) {
  const [preview, setPreview] = useState<Model | null>(null);
  return (
    <SetCardPreviewContext value={setPreview}>
      <CardPreviewContext value={preview}>{children}</CardPreviewContext>
    </SetCardPreviewContext>
  );
}
