export type ViewId =
  | "dashboard"
  | "chat"
  | "image"
  | "video"
  | "voice"
  | "stories"
  | "documents"
  | "agents"
  | "dataset"
  | "training"
  | "benchmark"
  | "models"
  | "jobs"
  | "diagnostics"
  | "settings"
  | "help";

export type View = { id: ViewId; label: string };

export type Workspace = {
  label: string;
  /** The first view is where the workspace opens. */
  views: View[];
};

export const HOME: View = { id: "dashboard", label: "Home" };

/** What someone is here to do, left to right in the top bar. A workspace with
 *  more than one view shows them as a second row. */
export const WORKSPACES: Workspace[] = [
  { label: "Image", views: [{ id: "image", label: "Image" }] },
  { label: "Chat", views: [{ id: "chat", label: "Chat" }] },
  { label: "Video", views: [{ id: "video", label: "Video" }] },
  { label: "Voice", views: [{ id: "voice", label: "Voice" }] },
  { label: "Stories", views: [{ id: "stories", label: "Stories" }] },
  {
    label: "Train",
    views: [
      { id: "dataset", label: "Dataset" },
      { id: "training", label: "Training" },
      { id: "benchmark", label: "Benchmark" },
    ],
  },
  { label: "Documents", views: [{ id: "documents", label: "Documents" }] },
  { label: "Agents", views: [{ id: "agents", label: "Agents" }] },
  { label: "Models", views: [{ id: "models", label: "Models" }] },
];

/** Running the app itself, at the right end of the bar. */
export const UTILITIES: Workspace[] = [
  { label: "Jobs", views: [{ id: "jobs", label: "Jobs" }] },
  {
    label: "Settings",
    views: [
      { id: "settings", label: "Settings" },
      { id: "diagnostics", label: "Diagnostics" },
    ],
  },
  { label: "Help", views: [{ id: "help", label: "Help" }] },
];

/** Every view; the command palette and the page host read this list. */
export const VIEWS: View[] = [HOME, ...[...WORKSPACES, ...UTILITIES].flatMap((w) => w.views)];

/** The workspace a view belongs to; Home has none. */
export function workspaceOf(view: ViewId): Workspace | undefined {
  return [...WORKSPACES, ...UTILITIES].find((w) => w.views.some((v) => v.id === view));
}

export function isViewId(value: string): value is ViewId {
  return VIEWS.some((v) => v.id === value);
}
