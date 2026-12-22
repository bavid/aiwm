import { useState } from "react";
import { useAbout, useRuntimes } from "../lib/hooks";
import { VIEW_GROUPS, type ViewId } from "./views";
import "./sidebar.css";

const COLLAPSED_KEY = "aiwm:sidebar-collapsed";

type Props = {
  active: ViewId;
  onNavigate: (view: ViewId) => void;
};

/** The persistent, collapsible navigation. Collapsed it shows icons only, so
 *  every item keeps its name as a tooltip. */
export function Sidebar({ active, onNavigate }: Props) {
  const [isCollapsed, setIsCollapsed] = useState(
    () => window.localStorage.getItem(COLLAPSED_KEY) === "true",
  );
  const about = useAbout();
  const { data: runtimes } = useRuntimes();
  const online = (runtimes ?? []).filter((r) => r.health === "healthy").length;

  const toggleCollapsed = () => {
    const next = !isCollapsed;
    setIsCollapsed(next);
    try {
      window.localStorage.setItem(COLLAPSED_KEY, String(next));
    } catch {
      /* localStorage unavailable -- collapse state just won't stick */
    }
  };

  return (
    <aside className="sidebar" data-collapsed={isCollapsed} aria-label="Primary">
      <div className="brand">
        <div className="brand__mark">Ai</div>
        <div className="brand__meta">
          <div className="brand__name">AIWM</div>
          <div className="brand__rig">{about?.offline_mode ? "offline" : "Workstation Manager"}</div>
        </div>
      </div>

      <nav className="nav" aria-label="Views">
        {VIEW_GROUPS.map((group) => (
          <div key={group.label ?? "start"} className="nav__group">
            {group.label && <h2 className="nav__label">{group.label}</h2>}
            {group.views.map((view) => (
              <button
                key={view.id}
                type="button"
                className="navitem"
                aria-current={view.id === active ? "page" : undefined}
                aria-label={view.label}
                title={isCollapsed ? view.label : undefined}
                onClick={() => onNavigate(view.id)}
              >
                {view.icon}
                <span className="label">{view.label}</span>
              </button>
            ))}
          </div>
        ))}
      </nav>

      <div className="sidebar__spacer" />

      <div className="sidebar__status">
        <span className="status-dot" data-state={online > 0 ? "healthy" : undefined} />
        <span>{runtimes ? `${online} of ${runtimes.length} runtimes online` : "…"}</span>
      </div>
      <button
        type="button"
        className="collapse-btn"
        onClick={toggleCollapsed}
        aria-label={isCollapsed ? "Expand sidebar" : "Collapse sidebar"}
      >
        <svg viewBox="0 0 20 20">
          <path d="M12.5 4 7 10l5.5 6" />
        </svg>
        <span className="label">Collapse</span>
      </button>
    </aside>
  );
}
