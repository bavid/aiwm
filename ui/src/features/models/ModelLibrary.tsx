import { useMemo, useState } from "react";
import {
  useBenchmarks,
  useJobs,
  useModelTags,
  usePinnedModels,
  useTelemetry,
} from "../../lib/hooks";
import { isJobActive, type Job, type Model } from "../../lib/ipc";
import { formatGiB } from "../../lib/units";
import { groupModels, matchesSearch } from "./library-groups";
import { ModelBar } from "./ModelBar";

/** The scale of the bars when there is no card to measure against. */
const FALLBACK_CARD_MB = 16 * 1024;
function targetOf(job: Job): string {
  const params = job.params as { target_model_id?: string } | null;
  return params?.target_model_id ?? job.model_id ?? "";
}

/** Everything installed, grouped by what it is for, each model a bar drawn to
 *  scale against the graphics card. */
export function ModelLibrary({ models, error }: { models: Model[] | null; error: string | null }) {
  const { data: benchmarks } = useBenchmarks();
  const { data: jobs } = useJobs();
  const { data: tagMap } = useModelTags();
  const { isPinned, toggle: togglePin } = usePinnedModels();
  const [query, setQuery] = useState("");
  const [isFittingOnly, setIsFittingOnly] = useState(false);
  const [tagFilter, setTagFilter] = useState<string | null>(null);

  const tags = useMemo(() => tagMap ?? {}, [tagMap]);
  const allTags = useMemo(() => [...new Set(Object.values(tags).flat())].sort(), [tags]);
  const benchmarkOf = new Map((benchmarks ?? []).map((b) => [b.model_id, b]));
  const activeOf = (type: string) =>
    new Set((jobs ?? []).filter((j) => j.job_type === type && isJobActive(j.state)).map(targetOf));
  const testing = activeOf("bench");
  const checking = activeOf("upgrade_check");

  const { telemetry } = useTelemetry();
  const gpu = telemetry?.gpu.state === "available" ? telemetry.gpu : null;
  const cardMb = gpu?.vram_total_mb ?? FALLBACK_CARD_MB;
  const isTooBig = (m: Model) => (m.vram_estimate_mb ?? 0) > cardMb;

  const installed = models ?? [];
  const tooBig = installed.filter(isTooBig).length;
  const shown = installed.filter((m) => {
    const own = tags[m.id] ?? [];
    if (isFittingOnly && isTooBig(m)) return false;
    return (!tagFilter || own.includes(tagFilter)) && matchesSearch(m, own, query.trim());
  });
  const scaleMb = Math.max(cardMb, ...shown.map((m) => m.vram_estimate_mb ?? 0));
  const isFiltered = shown.length !== installed.length;

  return (
    <section className="library" aria-labelledby="library-h">
      <header className="card__head">
        <h2 id="library-h">Model library</h2>
        <span className="card__sub numeric">
          {isFiltered ? `${shown.length} of ${installed.length}` : `${installed.length} installed`}
        </span>
      </header>
      {error && <p className="muted">Could not load models: {error}</p>}
      {models && installed.length === 0 && (
        <p className="muted">No models yet — get your first one under “Add models”.</p>
      )}
      {installed.length > 0 && (
        <div className="library__filter">
          <input
            type="search"
            className="library__search"
            aria-label="Search models"
            placeholder="Search name, family, role or tag…"
            value={query}
            spellCheck={false}
            onChange={(e) => setQuery(e.target.value)}
          />
          {allTags.map((t) => (
            <button
              key={t}
              type="button"
              className="chip"
              aria-pressed={tagFilter === t}
              onClick={() => setTagFilter(tagFilter === t ? null : t)}
            >
              {t}
            </button>
          ))}
          {tooBig > 0 && (
            <label className="library__fits">
              <input
                type="checkbox"
                checked={isFittingOnly}
                onChange={(e) => setIsFittingOnly(e.target.checked)}
              />
              Hide {tooBig} too big for the card
            </label>
          )}
        </div>
      )}
      {installed.length > 0 && shown.length === 0 && (
        <p className="muted">No model matches this filter.</p>
      )}
      {shown.length > 0 && (
        <div className="library__scale">
          <div className="library__edge" style={{ left: `calc((100% - var(--pin)) * ${cardMb / scaleMb})` }}>
            <span className="numeric">
              {formatGiB(cardMb, 0)}, {gpu ? "your card ends here" : "assumed card size"}
            </span>
          </div>
          {groupModels(shown, isPinned).map((group) => (
            <section key={group.label} aria-label={group.label}>
              <h3>
                {group.label} <span className="numeric">{group.models.length}</span>
              </h3>
              <ul className="library__bars">
                {group.models.map((m) => (
                  <ModelBar
                    key={m.id}
                    model={m}
                    cardMb={cardMb}
                    scaleMb={scaleMb}
                    bench={benchmarkOf.get(m.id)}
                    tags={tags[m.id] ?? []}
                    isPinned={isPinned(m.id)}
                    isTesting={testing.has(m.id)}
                    isChecking={checking.has(m.id)}
                    onTogglePin={() => togglePin(m.id)}
                  />
                ))}
              </ul>
            </section>
          ))}
        </div>
      )}
    </section>
  );
}
