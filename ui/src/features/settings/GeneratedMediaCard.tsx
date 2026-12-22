import { useId, useState } from "react";
import { HelpHint } from "../../components/HelpHint";
import { openFolder } from "../../lib/browse";
import { humanize } from "../../lib/errors";
import { useAbout } from "../../lib/hooks";
import { cleanupOutputs, type RetentionConfig, type SweepResult } from "../../lib/ipc";
import { formatGB } from "../../lib/units";
import type { SectionProps } from "./settings-form";

type Props = SectionProps & {
  /** The retention rules as saved -- these, not the form's, are what runs. */
  saved: RetentionConfig;
  dirty: boolean;
};

/** Where generated images and clips live, and when old ones are pruned. */
export function GeneratedMediaCard({ form, patch, saved, dirty }: Props) {
  const about = useAbout();
  const [cleaning, setCleaning] = useState(false);
  const [cleanupResult, setCleanupResult] = useState<SweepResult | null>(null);
  const [cleanupError, setCleanupError] = useState<string | null>(null);
  const [revealError, setRevealError] = useState<string | null>(null);
  const ids = useId();
  const id = (name: string) => `${ids}-${name}`;
  const patchRetention = (next: Partial<RetentionConfig>) =>
    patch({ retention: { ...form.retention, ...next } });
  const retentionActive = saved.max_age_days > 0 || saved.max_total_mb > 0;

  const handleCleanup = async () => {
    setCleaning(true);
    setCleanupError(null);
    setCleanupResult(null);
    try {
      setCleanupResult(await cleanupOutputs());
    } catch (e) {
      setCleanupError(humanize(e));
    } finally {
      setCleaning(false);
    }
  };


  return (
    <section className="card set-group">
      <header className="card__head">
        <h2>Generated media</h2>
        <span className="card__sub">retention applies immediately, no restart</span>
      </header>
      <dl className="set-kv">
        <dt>Folder</dt>
        <dd>{about?.outputs_dir ?? "…"}</dd>
        <dt>Size</dt>
        <dd className="numeric">
          {about ? formatGB(about.outputs_bytes, 2) : "…"}
          {about?.outputs_dir && (
            <button
              type="button"
              className="set-reveal"
              onClick={() =>
                void openFolder(about.outputs_dir).then(setRevealError)
              }
            >
              reveal
            </button>
          )}
        </dd>
      </dl>
      {revealError && (
        <p className="error-text" role="alert">
          {revealError}
        </p>
      )}
      <p className="muted">
        Images and video clips are kept until you delete them — video files are
        large and this folder grows fast. Set an age and/or size limit below to
        have old outputs pruned automatically; both at <code>0</code> keeps
        everything forever (the previous behaviour).
      </p>
      <div className="field">
        <span>
          <label htmlFor={id("age")}>
            Delete outputs older than (days, 0 = no age limit)
          </label>
          <HelpHint area="settings" setting="retention-age" describes={id("age")} />
        </span>
        <input
          id={id("age")}
          type="number"
          min={0}
          step={1}
          value={form.retention.max_age_days}
          onChange={(e) =>
            patchRetention({ max_age_days: Math.max(0, Number(e.target.value) || 0) })
          }
        />
      </div>
      <div className="field">
        <span>
          <label htmlFor={id("size")}>Keep total size under (MB, 0 = no size limit)</label>
          <HelpHint area="settings" setting="retention-size" describes={id("size")} />
        </span>
        <input
          id={id("size")}
          type="number"
          min={0}
          step={100}
          value={form.retention.max_total_mb}
          onChange={(e) =>
            patchRetention({ max_total_mb: Math.max(0, Number(e.target.value) || 0) })
          }
        />
      </div>
      {dirty && (
        <p className="muted">Save below before "Clean up now" uses the new limits.</p>
      )}
      <div className="set-cleanup">
        <button
          id={id("cleanup")}
          type="button"
          className="btn"
          disabled={cleaning || !retentionActive}
          aria-describedby={retentionActive ? undefined : id("cleanup-why")}
          onClick={handleCleanup}
        >
          {cleaning ? "Cleaning up…" : "Clean up now"}
        </button>
        {!retentionActive && (
          <span id={id("cleanup-why")} className="visually-hidden">
            Set an age or size limit above (and save) to enable this.
          </span>
        )}
        <HelpHint area="settings" setting="clean-up-now" describes={id("cleanup")} />
        {cleanupResult && (
          <span className="muted numeric">
            {cleanupResult.deleted_files === 0
              ? "nothing to remove"
              : `removed ${cleanupResult.deleted_files} file(s), freed ${formatGB(cleanupResult.freed_bytes, 2)}`}
            {cleanupResult.errors.length > 0 &&
              ` — ${cleanupResult.errors.length} could not be removed`}
          </span>
        )}
        {cleanupError && <span className="error-text">{cleanupError}</span>}
      </div>
    </section>
  );
}
