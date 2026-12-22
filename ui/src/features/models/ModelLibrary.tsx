import { useMemo, useState } from "react";
import { HelpHint } from "../../components/HelpHint";
import { useBenchmarks, useJobs, useModelTags, usePinnedModels } from "../../lib/hooks";
import { isJobActive, type Benchmark, type Job, type Model } from "../../lib/ipc";
import { formatGB, formatGiB } from "../../lib/units";
import { groupModels, matchesSearch, modelFacts } from "./library-groups";
import { NameCell, RoleCell, ScoreCell, TagCell, UpgradeCell } from "./library-cells";
import { DeleteButton } from "./StoragePanel";

const COLUMN_COUNT = 6;

function targetOf(job: Job): string {
  const params = job.params as { target_model_id?: string } | null;
  return params?.target_model_id ?? job.model_id ?? "";
}

/** Roles are the user's call only for files that can hold a conversation;
 *  image and video models have theirs from the import. */
const canEditRoles = (m: Model): boolean =>
  m.format === "gguf" && !m.roles.some((r) => r === "base_diffusion" || r === "base_video");

/** Everything installed, grouped by what it is for. */
export function ModelLibrary({ models, error }: { models: Model[] | null; error: string | null }) {
  const { data: benchmarks } = useBenchmarks();
  const { data: jobs } = useJobs();
  const { data: tagMap } = useModelTags();
  const { isPinned, toggle: togglePin } = usePinnedModels();
  const [query, setQuery] = useState("");
  const [tagFilter, setTagFilter] = useState<string | null>(null);

  const tags = useMemo(() => tagMap ?? {}, [tagMap]);
  const allTags = useMemo(() => [...new Set(Object.values(tags).flat())].sort(), [tags]);
  const benchmarkOf = new Map((benchmarks ?? []).map((b) => [b.model_id, b]));
  const activeOf = (type: string) =>
    new Set((jobs ?? []).filter((j) => j.job_type === type && isJobActive(j.state)).map(targetOf));
  const testing = activeOf("bench");
  const checking = activeOf("upgrade_check");

  const installed = models ?? [];
  const shown = installed.filter((m) => {
    const own = tags[m.id] ?? [];
    return (!tagFilter || own.includes(tagFilter)) && matchesSearch(m, own, query.trim());
  });
  const isFiltered = shown.length !== installed.length;

  return (
    <section className="card card--wide">
      <header className="card__head">
        <h2>Model library</h2>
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
        </div>
      )}
      {installed.length > 0 && shown.length === 0 && (
        <p className="muted">No model matches this filter.</p>
      )}
      {shown.length > 0 && (
        <div className="model-table__scroll">
          <table className="model-table">
            <thead>
              <tr>
                <th scope="col">Model</th>
                <th scope="col">Size</th>
                <th scope="col">
                  VRAM est. <HelpHint area="models" setting="vram-estimate" />
                </th>
                <th scope="col">
                  Score <HelpHint area="models" setting="score" />
                </th>
                <th scope="col">
                  Roles &amp; tags <HelpHint area="models" setting="roles" />
                </th>
                <th scope="col">
                  <span className="visually-hidden">Actions</span>{" "}
                  <HelpHint area="models" setting="better" />
                </th>
              </tr>
            </thead>
            {groupModels(shown, isPinned).map((group) => (
              <tbody key={group.label}>
                <tr className="model-table__group">
                  <th scope="rowgroup" colSpan={COLUMN_COUNT}>
                    {group.label} <span className="numeric">{group.models.length}</span>
                  </th>
                </tr>
                {group.models.map((m) => (
                  <ModelRow
                    key={m.id}
                    model={m}
                    bench={benchmarkOf.get(m.id)}
                    tags={tags[m.id] ?? []}
                    isPinned={isPinned(m.id)}
                    isTesting={testing.has(m.id)}
                    isChecking={checking.has(m.id)}
                    onTogglePin={() => togglePin(m.id)}
                  />
                ))}
              </tbody>
            ))}
          </table>
        </div>
      )}
    </section>
  );
}

type RowProps = {
  model: Model;
  bench: Benchmark | undefined;
  tags: string[];
  isPinned: boolean;
  isTesting: boolean;
  isChecking: boolean;
  onTogglePin: () => void;
};

function ModelRow({ model, bench, tags, isPinned, isTesting, isChecking, onTogglePin }: RowProps) {
  return (
    <tr>
      <td title={model.file_path}>
        <div className="model-name">
          <button
            type="button"
            className="pin-star"
            data-on={isPinned}
            onClick={onTogglePin}
            title={isPinned ? "Unpin" : "Pin for quick access"}
            aria-label={isPinned ? `Unpin ${model.name}` : `Pin ${model.name}`}
          >
            {isPinned ? "★" : "☆"}
          </button>
          <div>
            <NameCell modelId={model.id} name={model.name} />
            <div className="model-name__facts">{modelFacts(model)}</div>
          </div>
        </div>
      </td>
      <td className="numeric">{formatGB(model.size_bytes)}</td>
      <td className="numeric">
        {model.vram_estimate_mb == null ? "—" : formatGiB(model.vram_estimate_mb)}
      </td>
      <td>
        <ScoreCell model={model} bench={bench} testing={isTesting} />
      </td>
      <td>
        <div className="model-table__labels">
          <RoleCell modelId={model.id} roles={model.roles} editable={canEditRoles(model)} />
          <TagCell modelId={model.id} tags={tags} />
        </div>
      </td>
      <td>
        <div className="model-table__actions">
          <UpgradeCell model={model} checking={isChecking} />
          <DeleteButton model={model} />
        </div>
      </td>
    </tr>
  );
}
