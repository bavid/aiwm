import { useJobs } from "../lib/hooks";
import { isJobActive } from "../lib/ipc";
import { HOME, UTILITIES, WORKSPACES, workspaceOf, type ViewId, type Workspace } from "./views";
import "./top-bar.css";

type Props = {
  active: ViewId;
  onNavigate: (view: ViewId) => void;
  onOpenSearch: () => void;
};

/** The app's navigation, painted in the colour of the workspace on screen. */
export function TopBar({ active, onNavigate, onOpenSearch }: Props) {
  const { data: jobs } = useJobs();
  const activeJobs = (jobs ?? []).filter((j) => isJobActive(j.state)).length;
  const current = workspaceOf(active);

  const workspaceButton = (workspace: Workspace) => {
    const isCurrent = workspace === current;
    const hasPages = workspace.views.length > 1;
    // A workspace with several views marks the exact page in the second row.
    const ariaCurrent = isCurrent ? (hasPages ? "true" : "page") : undefined;
    return (
      <button
        key={workspace.label}
        type="button"
        className="topbar__item"
        aria-current={ariaCurrent}
        onClick={() => {
          if (!isCurrent) onNavigate(workspace.views[0].id);
        }}
      >
        {workspace.label}
        {workspace.label === "Jobs" && activeJobs > 0 && (
          <span className="topbar__count numeric" aria-hidden="true">
            {activeJobs}
          </span>
        )}
      </button>
    );
  };

  return (
    <header className="topbar">
      <nav aria-label="Views">
        <div className="topbar__row">
          <button
            type="button"
            className="topbar__logo"
            aria-label={`AIWM, ${HOME.label}`}
            aria-current={active === HOME.id ? "page" : undefined}
            onClick={() => onNavigate(HOME.id)}
          >
            AIWM
          </button>
          <div className="topbar__workspaces">{WORKSPACES.map(workspaceButton)}</div>
          <div className="topbar__utilities">
            <button type="button" className="topbar__item" onClick={onOpenSearch}>
              Search <kbd>Ctrl K</kbd>
            </button>
            {UTILITIES.map(workspaceButton)}
          </div>
        </div>
        {current && current.views.length > 1 && (
          <div className="topbar__pages" role="group" aria-label={`${current.label} pages`}>
            {current.views.map((view) => (
              <button
                key={view.id}
                type="button"
                className="topbar__page"
                aria-current={view.id === active ? "page" : undefined}
                onClick={() => onNavigate(view.id)}
              >
                {view.label}
              </button>
            ))}
          </div>
        )}
      </nav>
    </header>
  );
}
