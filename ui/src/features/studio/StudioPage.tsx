import { useId, type ReactNode } from "react";
import { QueueList } from "../../components/QueueList";
import { SessionSidebar, type SessionSidebarLabels } from "../../components/SessionSidebar";
import { cancelJob } from "../../lib/ipc";
import { Gallery } from "./Gallery";
import { promptOf } from "./studio-params";
import type { Studio } from "./use-studio";
import "./studio.css";

type Props = {
  studio: Studio;
  kind: "image" | "video";
  labels: SessionSidebarLabels;
  /** The `?` for the session list; gets the list's id to describe. */
  sessionsHint: (sidebarId: string) => ReactNode;
  form: ReactNode;
  result: ReactNode;
};

/** The studios' shared page: sessions on the left, the form beside what it
 *  produces, and the session's gallery below. */
export function StudioPage({ studio, kind, labels, sessionsHint, form, result }: Props) {
  const sidebarId = useId();
  return (
    <div className="session-page">
      <div className="session-page__sidebar" id={sidebarId}>
        <SessionSidebar
          capability={kind}
          labels={labels}
          activeId={studio.sessionId}
          onChange={studio.setSessionId}
          sessions={studio.sessions}
          onRefetch={studio.refetchSessions}
          nameOnCreate
        />
        <p className="session-page__sidebar-hint">{sessionsHint(sidebarId)}</p>
      </div>
      <div className="studio">
        <section className="card studio__form">
          {form}
          {studio.error && (
            <p className="error-text" role="alert">
              {studio.error}
            </p>
          )}
        </section>
        <div className="studio__output">
          <section className="card">
            <header className="card__head">
              <h2>Result</h2>
              {studio.selected && <span className="card__sub">{studio.selected.state}</span>}
            </header>
            {result}
          </section>
          <QueueList
            jobType={kind}
            jobs={studio.jobs}
            modelNames={studio.modelNames}
            selectedId={studio.selectedId}
            onSelect={studio.select}
            onCancel={cancelJob}
            promptOf={(job) => promptOf(job) || "untitled"}
          />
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
      </div>
    </div>
  );
}
