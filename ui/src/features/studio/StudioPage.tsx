import { useId, useMemo, type KeyboardEvent, type ReactNode } from "react";
import { QueueList } from "../../components/QueueList";
import { SessionSidebar, type SessionSidebarLabels } from "../../components/SessionSidebar";
import { cancelJob, isJobActive } from "../../lib/ipc";
import { Gallery } from "./Gallery";
import { StudioPanelsContext, type PanelId } from "./panel-context";
import { StudioPanel } from "./panels";
import { promptOf } from "./studio-params";
import type { Studio } from "./use-studio";
import "./studio.css";

type Props = {
  studio: Studio;
  kind: "image" | "video";
  labels: SessionSidebarLabels;
  /** The `?` for the session list; gets the list's id to describe. */
  sessionsHint: (sidebarId: string) => ReactNode;
  /** The rail's name for the source-image drawer. */
  sourceLabel: string;
  openPanel: PanelId | null;
  onOpenPanel: (panel: PanelId | null) => void;
  /** The prompt bar under the picture, and the drawers that belong to it. */
  form: ReactNode;
  result: ReactNode;
};

const ICONS: Record<PanelId, ReactNode> = {
  settings: <path d="M4 7h9M17 7h3M4 17h3M11 17h9M15 4v6M9 14v6" />,
  source: <path d="M3 4h18v16H3zM3 16l5-5 4 4 3-3 6 5" />,
  assistant: <path d="M4 4h16v12h-8l-5 4v-4H4zM8 8.5h8M8 12h5" />,
  sessions: <path d="M3 6h7l2 3h9v11H3z" />,
  queue: <path d="M4 6h16M4 12h16M4 18h9" />,
};

/** The studios' shared page: the picture fills it, the prompt sits under the
 *  picture, tools open from the rail on the left, finished work runs down the
 *  right. */
export function StudioPage({
  studio,
  kind,
  labels,
  sessionsHint,
  sourceLabel,
  openPanel,
  onOpenPanel,
  form,
  result,
}: Props) {
  const sessionsId = useId();
  const prefix = useId();
  const panels = useMemo(() => {
    const domId = (panel: PanelId) => `${prefix}-${panel}`;
    return { openPanel, setOpenPanel: onOpenPanel, domId };
  }, [prefix, openPanel, onOpenPanel]);

  /** Escape closes the drawer the focus is in. An open `?` hint inside it takes
   *  the key first. */
  const closeOnEscape = (e: KeyboardEvent<HTMLElement>) => {
    const target = e.target as HTMLElement;
    if (e.key !== "Escape" || openPanel === null || e.defaultPrevented) return;
    if (!target.closest(".studio__panel, .studio__rail")) return;
    onOpenPanel(null);
    e.currentTarget
      .querySelector<HTMLElement>(`[aria-controls="${panels.domId(openPanel)}"]`)
      ?.focus();
  };
  const waiting = studio.jobs.filter((j) => j.job_type === kind && isJobActive(j.state)).length;
  const tools: { id: PanelId; label: string }[] = [
    { id: "settings", label: "Settings" },
    { id: "source", label: sourceLabel },
    { id: "assistant", label: "Assistant" },
    { id: "sessions", label: "Sessions" },
    { id: "queue", label: "Queue" },
  ];

  return (
    <StudioPanelsContext value={panels}>
      {/* Only catches Escape bubbling from the drawers; not itself a control. */}
      {/* eslint-disable-next-line jsx-a11y/no-static-element-interactions */}
      <div className="studio" onKeyDown={closeOnEscape}>
        <div className="studio__rail" role="group" aria-label="Tools">
          {tools.map(({ id, label }) => (
            <button
              key={id}
              type="button"
              className="studio__tool"
              aria-expanded={openPanel === id}
              aria-controls={panels.domId(id)}
              onClick={() => onOpenPanel(openPanel === id ? null : id)}
            >
              <svg viewBox="0 0 24 24" aria-hidden="true">
                {ICONS[id]}
              </svg>
              {label}
              {id === "queue" && waiting > 0 && (
                <span className="studio__badge numeric" aria-hidden="true">
                  {waiting}
                </span>
              )}
            </button>
          ))}
        </div>

        <StudioPanel id="sessions" title="Sessions">
          <div id={sessionsId}>
            <SessionSidebar
              capability={kind}
              labels={labels}
              activeId={studio.sessionId}
              onChange={studio.setSessionId}
              sessions={studio.sessions}
              onRefetch={studio.refetchSessions}
              nameOnCreate
            />
          </div>
          {sessionsHint(sessionsId)}
        </StudioPanel>
        <StudioPanel id="queue" title="Queue" isTitled={false}>
          <QueueList
            jobType={kind}
            jobs={studio.jobs}
            modelNames={studio.modelNames}
            selectedId={studio.selectedId}
            onSelect={studio.select}
            onCancel={cancelJob}
            promptOf={(job) => promptOf(job) || "untitled"}
          />
        </StudioPanel>

        {form}

        <section className="studio__stage" aria-label="Result">
          {studio.error && (
            <div className="studio__error">
              <p role="alert">{studio.error}</p>
              <button type="button" className="btn btn--sm" onClick={() => studio.setError(null)}>
                Dismiss
              </button>
            </div>
          )}
          {result}
        </section>

        {/* Keyed by session: another session starts at its first page. */}
        <Gallery
          key={studio.sessionId}
          kind={kind}
          jobs={studio.gallery}
          port={studio.port}
          selectedId={studio.selectedId}
          onSelect={studio.select}
          onDelete={(id) => void studio.remove(id)}
        />
      </div>
    </StudioPanelsContext>
  );
}
