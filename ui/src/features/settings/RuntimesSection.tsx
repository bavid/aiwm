import { useId } from "react";
import { HelpHint } from "../../components/HelpHint";
import type { ComfyConfig, LlamaConfig } from "../../lib/ipc";
import { numeric, type SectionProps } from "./settings-form";

const VRAM_MODES: { value: string; label: string }[] = [
  { value: "auto", label: "Auto — let ComfyUI decide from the card" },
  { value: "highvram", label: "High VRAM — keep everything on the GPU" },
  { value: "normalvram", label: "Normal VRAM" },
  { value: "lowvram", label: "Low VRAM — offload aggressively (helps Flux on 16 GB)" },
  { value: "novram", label: "No VRAM — minimal GPU use (slow)" },
];

/** How llama.cpp and ComfyUI are started. */
export function RuntimesSection({ form, patch }: SectionProps) {
  const ids = useId();
  const id = (name: string) => `${ids}-${name}`;
  const patchLlama = (next: Partial<LlamaConfig>) =>
    patch({ llama: { ...form.llama, ...next } });
  const patchComfy = (next: Partial<ComfyConfig>) =>
    patch({ comfyui: { ...form.comfyui, ...next } });

  return (
    <>
      <section className="card set-group">
        <header className="card__head">
          <h2>llama.cpp</h2>
          <span className="card__sub">applies on the next model load</span>
        </header>
        <div className="set-grid">
          <div className="field field--inline">
            <span>
              <label htmlFor={id("ngl")}>
                GPU layers (<code>-ngl</code>) — 999 offloads everything
              </label>
              <HelpHint area="settings" setting="gpu-layers" describes={id("ngl")} />
            </span>
            <input
              id={id("ngl")}
              type="number"
              min={0}
              value={form.llama.gpu_layers}
              onChange={(e) => patchLlama({ gpu_layers: numeric(e.target.value) })}
            />
          </div>
          <div className="field field--inline">
            <span>
              <label htmlFor={id("ctx")}>
                Context size (<code>-c</code>) — <code>0</code> caps the model's
                trained context
              </label>
              <HelpHint area="settings" setting="ctx-size" describes={id("ctx")} />
            </span>
            <input
              id={id("ctx")}
              type="number"
              min={0}
              step={1024}
              value={form.llama.ctx_size}
              onChange={(e) => patchLlama({ ctx_size: numeric(e.target.value) })}
            />
          </div>
          <div className="field field--inline">
            <span>
              <label htmlFor={id("timeout")}>Load timeout (seconds)</label>
              <HelpHint area="settings" setting="load-timeout" describes={id("timeout")} />
            </span>
            <input
              id={id("timeout")}
              type="number"
              min={10}
              max={3600}
              value={form.llama.load_timeout_secs}
              onChange={(e) => patchLlama({ load_timeout_secs: numeric(e.target.value) })}
            />
          </div>
        </div>
        <div className="set-toggle">
          <input
            id={id("flash")}
            type="checkbox"
            checked={form.llama.flash_attention}
            onChange={(e) => patchLlama({ flash_attention: e.target.checked })}
          />
          <label htmlFor={id("flash")}>
            <strong>Flash attention</strong> — <code>--flash-attn on</code>
          </label>
          <HelpHint area="settings" setting="flash-attention" describes={id("flash")} />
        </div>
        <div className="set-toggle">
          <input
            id={id("jinja")}
            type="checkbox"
            checked={form.llama.jinja}
            onChange={(e) => patchLlama({ jinja: e.target.checked })}
          />
          <label htmlFor={id("jinja")}>
            <strong>Jinja chat template</strong> — <code>--jinja</code>. Needed for
            tool calls (agents); correct for chat. Turn off only if a model's
            embedded template misbehaves.
          </label>
          <HelpHint area="settings" setting="jinja" describes={id("jinja")} />
        </div>
        <div className="field">
          <span>
            <label htmlFor={id("template")}>
              Chat template override — <code>--chat-template</code>, e.g.{" "}
              <code>qwen2.5-coder</code>. Empty = the GGUF's own.
            </label>
            <HelpHint area="settings" setting="chat-template" describes={id("template")} />
          </span>
          <input
            id={id("template")}
            type="text"
            value={form.llama.chat_template}
            spellCheck={false}
            onChange={(e) => patchLlama({ chat_template: e.target.value })}
          />
        </div>
      </section>

      <section className="card set-group">
        <header className="card__head">
          <h2>ComfyUI</h2>
          <span className="card__sub">
            applies live — restarts a running server for you
          </span>
        </header>
        <div className="field">
          <span>
            <label htmlFor={id("vram-mode")}>
              VRAM mode — the <code>--*vram</code> flag ComfyUI starts with
            </label>
            <HelpHint area="settings" setting="vram-mode" describes={id("vram-mode")} />
          </span>
          <select
            id={id("vram-mode")}
            value={form.comfyui.vram_mode}
            onChange={(e) => patchComfy({ vram_mode: e.target.value })}
          >
            {VRAM_MODES.map((m) => (
              <option key={m.value} value={m.value}>
                {m.label}
              </option>
            ))}
          </select>
        </div>
        <div className="set-grid">
          <div className="field field--inline">
            <span>
              <label htmlFor={id("reserve")}>
                Reserve VRAM (GB) — <code>--reserve-vram</code>, kept free for the
                OS. <code>0</code> = off. Helps avoid OOM on long video clips.
              </label>
              <HelpHint area="settings" setting="reserve-vram" describes={id("reserve")} />
            </span>
            <input
              id={id("reserve")}
              type="number"
              min={0}
              max={8}
              step={0.5}
              value={form.comfyui.reserve_vram_mb / 1024}
              onChange={(e) =>
                patchComfy({ reserve_vram_mb: Math.round(numeric(e.target.value, true) * 1024) })
              }
            />
          </div>
        </div>
        <div className="field">
          <span>
            <label htmlFor={id("extra")}>
              Extra args — appended verbatim (power users), e.g.{" "}
              <code>--fast --use-sage-attention</code>
            </label>
            <HelpHint area="settings" setting="extra-args" describes={id("extra")} />
          </span>
          <input
            id={id("extra")}
            type="text"
            value={form.comfyui.extra_args}
            spellCheck={false}
            onChange={(e) => patchComfy({ extra_args: e.target.value })}
          />
        </div>
      </section>
    </>
  );
}
