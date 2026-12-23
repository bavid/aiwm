import { createContext } from "react";

/** What the studio's side rail opens. */
export type PanelId = "settings" | "source" | "assistant" | "sessions" | "queue";

export type StudioPanels = {
  /** `null`: nothing is open, the picture has the room. */
  openPanel: PanelId | null;
  setOpenPanel: (panel: PanelId | null) => void;
  /** Image and Video are both mounted, so an id needs its studio in it. */
  domId: (panel: PanelId) => string;
};

export const StudioPanelsContext = createContext<StudioPanels>({
  openPanel: null,
  setOpenPanel: () => {},
  domId: (panel) => panel,
});
