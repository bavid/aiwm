import { useContext, type ReactNode } from "react";
import { StudioPanelsContext, type PanelId } from "./panel-context";

/** One drawer beside the stage. It stays mounted while closed, so a
 *  half-filled field keeps its text. */
export function StudioPanel({
  id,
  title,
  isTitled = true,
  children,
}: {
  id: PanelId;
  title: string;
  /** Off for contents that bring their own heading. */
  isTitled?: boolean;
  children: ReactNode;
}) {
  const { openPanel, domId } = useContext(StudioPanelsContext);
  return (
    <section
      id={domId(id)}
      className="studio__panel"
      aria-label={title}
      hidden={openPanel !== id}
    >
      {isTitled && <h2>{title}</h2>}
      {children}
    </section>
  );
}

/** Something set in a drawer that changes the next render, kept in sight next
 *  to the prompt: press it to open the drawer, or take it back with the ×. */
export function AskChip({
  panel,
  label,
  onRemove,
  removeLabel,
}: {
  panel: PanelId;
  label: string;
  onRemove: () => void;
  removeLabel: string;
}) {
  const { setOpenPanel } = useContext(StudioPanelsContext);
  return (
    <span className="ask-chip">
      <button type="button" onClick={() => setOpenPanel(panel)}>
        {label}
      </button>
      <button type="button" aria-label={removeLabel} onClick={onRemove}>
        ×
      </button>
    </span>
  );
}
