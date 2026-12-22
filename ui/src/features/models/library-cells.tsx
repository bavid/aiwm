import { useState } from "react";
import {
  benchmarkModel,
  isBenchmarkable,
  renameModel,
  setModelRoles,
  setModelTags,
  upgradeCheck,
  type Benchmark,
  type Model,
} from "../../lib/ipc";
import { formatGiB } from "../../lib/units";
import { useConfirm } from "../../lib/use-confirm";

const scoreBand = (score: number) =>
  score >= 70 ? "ok" : score >= 40 ? "warn" : "crit";

function scoreTitle(b: Benchmark): string {
  const bits = [
    b.gen_tps != null && `${b.gen_tps.toFixed(1)} tok/s generation`,
    b.prompt_tps != null && `${b.prompt_tps.toFixed(0)} tok/s prompt`,
    b.load_ms != null && `${(b.load_ms / 1000).toFixed(1)} s load`,
    b.vram_peak_mb != null && `${formatGiB(b.vram_peak_mb)} VRAM peak`,
    `stability ${(b.stability_score * 100).toFixed(0)}%`,
  ].filter(Boolean);
  return `Heuristic score (speed + fit + stability — not a quality score)\n${bits.join(" · ")}`;
}

export function ScoreCell({
  model,
  bench,
  testing,
}: {
  model: Model;
  bench: Benchmark | undefined;
  testing: boolean;
}) {
  const [err, setErr] = useState(false);
  const canTest = isBenchmarkable(model);

  const run = async () => {
    setErr(false);
    try {
      await benchmarkModel(model.id);
    } catch {
      setErr(true);
    }
  };

  if (testing) return <span className="score__testing">testing…</span>;

  return (
    <span className="score">
      {bench && (
        <span className={`score__pill score__pill--${scoreBand(bench.overall_score)}`} title={scoreTitle(bench)}>
          {bench.overall_score}
          {bench.gen_tps != null && <em> · {bench.gen_tps.toFixed(0)} t/s</em>}
        </span>
      )}
      {canTest && (
        <button type="button" className="score__test" onClick={run}>
          {err ? "retry" : bench ? "re-test" : "Test"}
        </button>
      )}
    </span>
  );
}

/** Click the name to edit it in place -- Enter/blur saves, Escape reverts.
 *  Optimistic, same pattern as `TagCell` below. Renaming only ever touches
 *  the library's own `name` column; the file on disk keeps its own name. */
export function NameCell({ modelId, name }: { modelId: string; name: string }) {
  const [editing, setEditing] = useState(false);
  const [draft, setDraft] = useState(name);
  const [local, setLocal] = useState<string | null>(null);
  const shown = local ?? name;

  const start = () => {
    setDraft(shown);
    setEditing(true);
  };

  const save = async () => {
    setEditing(false);
    const next = draft.trim();
    if (!next || next === shown) return;
    setLocal(next);
    try {
      const m = await renameModel(modelId, next);
      setLocal(m.name);
    } catch {
      setLocal(null); // let the poll restore the truth
    }
  };

  if (editing) {
    return (
      <input
        autoFocus
        className="namecell__input"
        value={draft}
        spellCheck={false}
        onChange={(e) => setDraft(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") e.currentTarget.blur();
          if (e.key === "Escape") {
            setDraft(shown);
            setEditing(false);
          }
        }}
        onBlur={save}
      />
    );
  }

  return (
    <button type="button" className="namecell" onClick={start}>
      {shown}
      <span className="visually-hidden"> — rename</span>
    </button>
  );
}

/** Chips with an ×, plus a "+" that reveals a one-tag input. Optimistic. */
export function TagCell({ modelId, tags }: { modelId: string; tags: string[] }) {
  const [adding, setAdding] = useState(false);
  const [draft, setDraft] = useState("");
  const [local, setLocal] = useState<string[] | null>(null);
  const shown = local ?? tags;

  const save = async (next: string[]) => {
    setLocal(next);
    try {
      const clean = await setModelTags(modelId, next);
      setLocal(clean);
    } catch {
      setLocal(null); // let the poll restore the truth
    }
  };

  const add = () => {
    const t = draft.trim().toLowerCase();
    setDraft("");
    setAdding(false);
    if (t && !shown.includes(t)) void save([...shown, t]);
  };

  return (
    <span className="tagcell">
      {shown.map((t) => (
        <span key={t} className="tagcell__chip">
          {t}
          <button
            type="button"
            aria-label={`Remove tag ${t}`}
            onClick={() => void save(shown.filter((x) => x !== t))}
          >
            ×
          </button>
        </span>
      ))}
      {adding ? (
        <input
          autoFocus
          className="tagcell__input"
          value={draft}
          placeholder="tag…"
          spellCheck={false}
          onChange={(e) => setDraft(e.target.value)}
          onKeyDown={(e) => {
            if (e.key === "Enter") add();
            if (e.key === "Escape") {
              setAdding(false);
              setDraft("");
            }
          }}
          onBlur={add}
        />
      ) : (
        <button type="button" className="tagcell__plus" onClick={() => setAdding(true)}>
          + tag
        </button>
      )}
    </span>
  );
}

/** The four functional roles the UI lets you toggle by hand (see `ROLES`
 *  above the import form). `base_diffusion`/`base_video`/`vae`/`text_encoder`
 *  are auto-assigned at import from the file kind and stay out of this list —
 *  toggling them here wouldn't mean anything. */
const EDITABLE_ROLES = ["chat", "coding", "reasoning", "embedding"];

/** Toggle chips for a GGUF model's roles — e.g. add `coding` to a model that
 *  was downloaded before that role existed, without re-importing it.
 *  Non-GGUF models (image/video) show their roles as plain text; those are
 *  auto-managed and not meant to be hand-edited here. */
export function RoleCell({
  modelId,
  roles,
  editable,
}: {
  modelId: string;
  roles: string[];
  editable: boolean;
}) {
  const [local, setLocal] = useState<string[] | null>(null);
  const [busy, setBusy] = useState(false);
  const shown = local ?? roles;

  if (!editable) return <span className="muted">{shown.join(", ") || "—"}</span>;

  const toggle = async (role: string) => {
    const next = shown.includes(role) ? shown.filter((r) => r !== role) : [...shown, role];
    setLocal(next);
    setBusy(true);
    try {
      const clean = await setModelRoles(modelId, next);
      setLocal(clean);
    } catch {
      setLocal(null); // let the poll restore the truth
    } finally {
      setBusy(false);
    }
  };

  return (
    <span className="rolecell">
      {EDITABLE_ROLES.map((r) => (
        <button
          key={r}
          type="button"
          className="chip"
          aria-pressed={shown.includes(r)}
          disabled={busy}
          onClick={() => toggle(r)}
        >
          {r}
        </button>
      ))}
    </span>
  );
}

/** "Is there something better?" — one online request, so ask first. */
export function UpgradeCell({ model, checking }: { model: Model; checking: boolean }) {
  const confirm = useConfirm();
  const run = async () => {
    await confirm({
      title: `Look for something better than “${model.name}”?`,
      body: "This asks Hugging Face for newer or bigger models (one online request), then your local model ranks the results.",
      confirmLabel: "Search online",
      action: () => upgradeCheck(model.id),
    });
  };

  if (checking) return <span className="score__testing">checking…</span>;
  return (
    <button type="button" className="score__test" onClick={run}>
      Better?
    </button>
  );
}
