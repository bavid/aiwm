import type { ReactNode } from "react";

export type ViewId =
  | "dashboard"
  | "chat"
  | "image"
  | "video"
  | "voice"
  | "stories"
  | "agents"
  | "dataset"
  | "training"
  | "benchmark"
  | "models"
  | "jobs"
  | "diagnostics"
  | "settings"
  | "help";

export type View = { id: ViewId; label: string; icon: ReactNode };

export type ViewGroup = {
  /** `null` for the start page, which stands on its own above the groups. */
  label: string | null;
  views: View[];
};

/** The app's views in sidebar order, grouped by what someone is there to do.
 *  The sidebar and the command palette both read this list. */
export const VIEW_GROUPS: ViewGroup[] = [
  {
    label: null,
    views: [
      {
        id: "dashboard",
        label: "Dashboard",
        icon: (
          <svg viewBox="0 0 20 20">
            <rect x="2.5" y="2.5" width="6.2" height="6.2" rx="1.4" />
            <rect x="11.3" y="2.5" width="6.2" height="10.3" rx="1.4" />
            <rect x="2.5" y="11.3" width="6.2" height="6.2" rx="1.4" />
            <rect x="11.3" y="15.4" width="6.2" height="2.1" rx="1" />
          </svg>
        ),
      },
    ],
  },
  {
    label: "Create",
    views: [
      {
        id: "chat",
        label: "Chat",
        icon: (
          <svg viewBox="0 0 20 20">
            <path d="M3 4.5h14a1 1 0 0 1 1 1V13a1 1 0 0 1-1 1H8l-3.6 3v-3H3a1 1 0 0 1-1-1V5.5a1 1 0 0 1 1-1Z" />
          </svg>
        ),
      },
      {
        id: "image",
        label: "Image",
        icon: (
          <svg viewBox="0 0 20 20">
            <rect x="2.5" y="3.5" width="15" height="13" rx="1.6" />
            <circle cx="7.3" cy="8" r="1.5" />
            <path d="m4 14 3.6-4 3 2.7 2.4-3 3 4.3" />
          </svg>
        ),
      },
      {
        id: "video",
        label: "Video",
        icon: (
          <svg viewBox="0 0 20 20">
            <rect x="2.5" y="4.5" width="12" height="11" rx="1.6" />
            <path d="M14.5 8.6 18 6.4v7.2l-3.5-2.2Z" />
          </svg>
        ),
      },
      {
        id: "voice",
        label: "Voice",
        icon: (
          <svg viewBox="0 0 20 20">
            <path d="M10 3.2a2.6 2.6 0 0 1 2.6 2.6v4.4a2.6 2.6 0 1 1-5.2 0V5.8A2.6 2.6 0 0 1 10 3.2Z" />
            <path d="M5.2 9.4v0.8a4.8 4.8 0 0 0 9.6 0v-0.8M10 15v2" />
          </svg>
        ),
      },
      {
        id: "stories",
        label: "Stories",
        icon: (
          <svg viewBox="0 0 20 20">
            <path d="M3 4.8c2-1 4.4-1 6.5.3v9.9c-2.1-1.3-4.5-1.3-6.5-.3Z" />
            <path d="M17 4.8c-2-1-4.4-1-6.5.3v9.9c2.1-1.3 4.5-1.3 6.5-.3Z" />
          </svg>
        ),
      },
      {
        id: "agents",
        label: "Agents",
        icon: (
          <svg viewBox="0 0 20 20">
            <rect x="2.8" y="3.5" width="14.4" height="10.3" rx="1.6" />
            <path d="M6.5 9.2l2 2-2 2M10.5 13.2h3M2.8 16.5h14.4" />
          </svg>
        ),
      },
    ],
  },
  {
    label: "Train",
    views: [
      {
        id: "dataset",
        label: "Dataset",
        icon: (
          <svg viewBox="0 0 20 20">
            <rect x="2.5" y="2.5" width="6" height="6" rx="1.2" />
            <rect x="11.5" y="2.5" width="6" height="6" rx="1.2" />
            <rect x="2.5" y="11.5" width="6" height="6" rx="1.2" />
            <rect x="11.5" y="11.5" width="6" height="6" rx="1.2" />
            <path d="M8.5 5.5h3M5.5 8.5v3M14.5 8.5v3M8.5 14.5h3" />
          </svg>
        ),
      },
      {
        id: "training",
        label: "Training",
        icon: (
          <svg viewBox="0 0 20 20">
            <path d="M2.5 15.5V9M7.2 15.5V5.5M11.8 15.5v-7M16.5 15.5v-11" />
            <path d="M2 17.5h16" />
          </svg>
        ),
      },
      {
        id: "benchmark",
        label: "Benchmark",
        icon: (
          <svg viewBox="0 0 20 20">
            <path d="M3.4 15.5a7.4 7.4 0 1 1 13.2 0" />
            <path d="M10 12.2 13.6 7" />
            <circle cx="10" cy="12.8" r="1.2" fill="currentColor" />
          </svg>
        ),
      },
    ],
  },
  {
    label: "Workstation",
    views: [
      {
        id: "models",
        label: "Models",
        icon: (
          <svg viewBox="0 0 20 20">
            <ellipse cx="10" cy="4.8" rx="6.8" ry="2.3" />
            <path d="M3.2 4.8V15c0 1.27 3.04 2.3 6.8 2.3s6.8-1.03 6.8-2.3V4.8" />
            <path d="M3.2 10c0 1.27 3.04 2.3 6.8 2.3s6.8-1.03 6.8-2.3" />
          </svg>
        ),
      },
      {
        id: "jobs",
        label: "Jobs",
        icon: (
          <svg viewBox="0 0 20 20">
            <path d="M3 5.5h14M3 10h14M3 14.5h9" />
            <circle cx="16.3" cy="14.5" r="1.1" fill="currentColor" />
          </svg>
        ),
      },
      {
        id: "diagnostics",
        label: "Diagnostics",
        icon: (
          <svg viewBox="0 0 20 20">
            <path d="M2.5 11.5 6 8l3 3.2L15 5l2.5 2.6" />
            <circle cx="10" cy="15.6" r="1" fill="currentColor" />
          </svg>
        ),
      },
      {
        id: "settings",
        label: "Settings",
        icon: (
          <svg viewBox="0 0 20 20">
            <circle cx="10" cy="10" r="2.6" />
            <path d="M10 2.8v2M10 15.2v2M17.2 10h-2M4.8 10h-2M15.1 4.9l-1.4 1.4M6.3 13.7l-1.4 1.4M15.1 15.1l-1.4-1.4M6.3 6.3 4.9 4.9" />
          </svg>
        ),
      },
      {
        id: "help",
        label: "Help",
        icon: (
          <svg viewBox="0 0 20 20">
            <circle cx="10" cy="10" r="7.4" />
            <path d="M7.6 8a2.4 2.4 0 1 1 3.4 2.2c-.7.35-1 .8-1 1.5v.5" />
            <circle cx="10" cy="14.6" r="0.9" fill="currentColor" />
          </svg>
        ),
      },
    ],
  },
];

export const VIEWS: View[] = VIEW_GROUPS.flatMap((g) => g.views);

export function isViewId(value: string): value is ViewId {
  return VIEWS.some((v) => v.id === value);
}
