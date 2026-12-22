import { jobOutputUrl } from "../../lib/ipc";
import { isFinished, type Turn } from "./turns";

/** One question and its answer. */
export function ChatTurn({
  turn,
  port,
  onCancel,
  onDelete,
}: {
  turn: Turn;
  port: number | null;
  onCancel: () => void;
  onDelete: () => void;
}) {
  const running = !isFinished(turn.state);
  const waiting = running && !turn.answer && turn.state !== "blocked";
  const isMedia = turn.kind !== "text";

  return (
    <div className="turn">
      <div className="turn__you">
        {isMedia && <span className="turn__cmd">/{turn.kind}</span>} {turn.prompt}
      </div>
      <div className="turn__answer" data-state={turn.state}>
        {isMedia ? (
          <MediaAnswer turn={turn} port={port} />
        ) : (
          <>
            {waiting && <span className="turn__wait">{turn.state}…</span>}
            {turn.answer && (
              <>
                {turn.answer}
                {running && (
                  <span className="turn__caret" aria-hidden="true">
                    ▍
                  </span>
                )}
              </>
            )}
          </>
        )}
        {turn.state === "failed" && (
          <span className="error-text">{turn.error ?? "failed"}</span>
        )}
        {turn.state === "blocked" && (
          <span className="error-text">{turn.error ?? "not enough VRAM free right now"}</span>
        )}
        {turn.state === "cancelled" && !turn.answer && <span className="muted">cancelled</span>}
      </div>
      <div className="turn__meta">
        {turn.model && <span>{turn.model}</span>}
        {turn.stats && <span>· {turn.stats}</span>}
        {turn.persona && (
          <span className="turn__persona">
            <span aria-hidden="true">{turn.persona.icon}</span> as {turn.persona.name}
          </span>
        )}
        {turn.state === "cancelled" && turn.answer && <span>· cancelled</span>}
        {running && (
          <button type="button" className="btn btn--sm" onClick={onCancel}>
            Stop
          </button>
        )}
        {!running && (
          <button type="button" className="btn btn--sm" onClick={onDelete} aria-label="Delete this message">
            Delete
          </button>
        )}
      </div>
    </div>
  );
}

function MediaAnswer({ turn, port }: { turn: Turn; port: number | null }) {
  const running = !isFinished(turn.state);

  if (turn.state === "completed" && port != null) {
    return turn.kind === "video" ? (
      <video className="turn__media" src={jobOutputUrl(port, turn.jobId)} controls preload="metadata" />
    ) : (
      <img className="turn__media" src={jobOutputUrl(port, turn.jobId)} alt={turn.prompt} />
    );
  }
  if (running) {
    return <span className="turn__wait">{turn.state === "blocked" ? "" : `${turn.state}…`}</span>;
  }
  return null;
}
