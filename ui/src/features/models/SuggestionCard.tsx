import { useState } from "react";
import { enqueueDownload, type RecommendCandidate } from "../../lib/ipc";
import { humanize } from "../../lib/errors";
import { filterDisplayTags } from "../../lib/tags";
import { compactCount, formatGB } from "../../lib/units";
import { FitBadge } from "./FitBadge";

/** One suggested model: the exact file that runs on this card, and the
 *  button that fetches it. There is no file list to choose from — the core
 *  already picked the best file that fits, and the repo is one click away. */
export function SuggestionCard({
  candidate,
  roles,
}: {
  candidate: RecommendCandidate;
  /** Roles stamped on the import, e.g. `["chat", "coding"]`. */
  roles?: string[];
}) {
  const [state, setState] = useState<"idle" | "working" | "queued">("idle");
  const [error, setError] = useState<string | null>(null);
  const { file } = candidate;
  const tags = filterDisplayTags(candidate.tags);
  const repoUrl = `https://huggingface.co/${candidate.id}`;

  const download = async () => {
    setState("working");
    setError(null);
    try {
      await enqueueDownload({
        url: file.download_url,
        filename: file.path,
        model_type: file.model_type,
        sha256: file.sha256 ?? undefined,
        size_bytes: file.size_bytes,
        roles,
        origin: { source: "hf", model_id: candidate.id, version: file.revision },
      });
      setState("queued");
    } catch (e) {
      setError(humanize(e));
      setState("idle");
    }
  };

  return (
    <li className="discover__row">
      <div className="discover__main">
        <div className="discover__title">
          <a href={repoUrl} target="_blank" rel="noopener noreferrer">
            {candidate.id}
          </a>
          <FitBadge fit={candidate.fit} vramMb={file.vram_mb} subject={candidate.id} />
          {candidate.llm_ranked && <span className="badge">picked by your local model</span>}
        </div>
        <p className="recommend__why">{candidate.why}</p>
        <div className="discover__meta numeric">
          {file.family && `${file.family} · `}
          <code>{file.path.split("/").pop()}</code> · {formatGB(file.size_bytes, 1)} · ↓{" "}
          {compactCount(candidate.downloads)}
          {candidate.last_modified && ` · updated ${candidate.last_modified.slice(0, 7)}`}
        </div>
        {tags.length > 0 && (
          <div className="discover__tags">
            {tags.map((t) => (
              <span key={t} className="chip">
                {t}
              </span>
            ))}
          </div>
        )}
        {error && (
          <p className="error-text" role="alert">
            {error}
          </p>
        )}
      </div>

      <div className="known__actions">
        {candidate.gated ? (
          <a className="btn btn--sm" href={repoUrl} target="_blank" rel="noopener noreferrer">
            Accept licence on Hugging Face
          </a>
        ) : (
          <button
            type="button"
            className="btn btn--primary btn--sm"
            disabled={state !== "idle"}
            onClick={download}
          >
            {state === "queued" ? "Queued ✓" : state === "working" ? "Adding…" : "Download"}
          </button>
        )}
      </div>
    </li>
  );
}
