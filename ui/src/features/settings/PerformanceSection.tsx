import { useId } from "react";
import { HelpHint } from "../../components/HelpHint";
import { useAbout } from "../../lib/hooks";
import type { AutoPreference } from "../../lib/ipc";
import { numeric, type SectionProps } from "./settings-form";

const AUTO_PREFS: { value: AutoPreference; label: string }[] = [
  { value: "balanced", label: "Balanced — speed, stability and size together" },
  { value: "fast", label: "Prefer fast — highest tokens/sec that still fits" },
  { value: "quality", label: "Prefer quality — biggest model that still fits" },
];

/** How much VRAM the scheduler plans with, and how Auto picks a model. */
export function PerformanceSection({ form, patch }: SectionProps) {
  const about = useAbout();
  const ids = useId();
  const id = (name: string) => `${ids}-${name}`;

  return (
    <>
      <section className="card set-group">
        <header className="card__head">
          <h2>Scheduler</h2>
          <span className="card__sub">restart to apply</span>
        </header>
        <div className="field field--inline">
          <span>
            <label htmlFor={id("budget")}>
              VRAM budget (MB) — <code>0</code> auto-detects the GPU
              {about ? ` · now planning against ${about.vram_budget_mb} MB` : ""}
            </label>
            <HelpHint area="settings" setting="vram-budget" describes={id("budget")} />
          </span>
          <input
            id={id("budget")}
            type="number"
            min={0}
            step={512}
            value={form.vram_budget_mb}
            onChange={(e) => patch({ vram_budget_mb: numeric(e.target.value) })}
          />
        </div>
      </section>

      <section className="card set-group">
        <header className="card__head">
          <h2>Model selection (Auto)</h2>
          <span className="card__sub">restart to apply</span>
        </header>
        <div className="field">
          <span>
            <label htmlFor={id("auto")}>
              When a job asks for <code>Auto</code>, rank the role's models by their
              benchmark (run “Test” on the Models tab) — a model that fits your VRAM
              budget always wins first. No benchmark data → most-recently-used.
            </label>
            <HelpHint area="settings" setting="auto-preference" describes={id("auto")} />
          </span>
          <select
            id={id("auto")}
            value={form.models.auto_preference}
            onChange={(e) =>
              patch({
                models: { ...form.models, auto_preference: e.target.value as AutoPreference },
              })
            }
          >
            {AUTO_PREFS.map((p) => (
              <option key={p.value} value={p.value}>
                {p.label}
              </option>
            ))}
          </select>
        </div>
      </section>
    </>
  );
}
