import { useId, useState } from "react";
import { HelpHint } from "../../components/HelpHint";
import { humanize } from "../../lib/errors";
import { enqueueDownload, importModel, type ModelType } from "../../lib/ipc";

const ROLES = ["chat", "coding", "reasoning", "embedding"];

const MODEL_TYPES: { value: ModelType; label: string; ext: string }[] = [
  { value: "chat", label: "Chat / LLM", ext: ".gguf" },
  { value: "checkpoint", label: "Image checkpoint", ext: ".safetensors" },
  { value: "diffusion_model", label: "Diffusion model / UNet", ext: ".safetensors, .gguf" },
  { value: "vae", label: "VAE", ext: ".safetensors" },
  { value: "lora", label: "LoRA", ext: ".safetensors" },
  { value: "text_encoder", label: "Text encoder / CLIP", ext: ".safetensors, .gguf" },
  { value: "clip_vision", label: "CLIP vision (character consistency)", ext: ".safetensors" },
  { value: "ip_adapter", label: "IP-Adapter (character consistency)", ext: ".safetensors" },
  { value: "video", label: "Video model", ext: ".safetensors, .gguf" },
  { value: "voice_model", label: "Voice model (TTS)", ext: ".onnx" },
  { value: "voice_data", label: "Voice data (voice presets)", ext: ".bin" },
  { value: "wd_tagger", label: "WD tagger (dataset captioner)", ext: ".onnx, .csv" },
  {
    value: "florence2_engine",
    label: "Florence-2 file (dataset captioner)",
    ext: "one file of the pinned snapshot",
  },
  {
    value: "qwen_vl_engine",
    label: "Qwen2.5-VL file (caption second opinion)",
    ext: "one file of the pinned snapshot",
  },
];

/** The last path segment of a URL, query/fragment stripped -- a reasonable
 *  download filename when the user pastes a plain link instead of a path. */
function filenameFromUrl(url: string): string {
  try {
    const { pathname } = new URL(url);
    const last = pathname.split("/").filter(Boolean).pop();
    return last ? decodeURIComponent(last) : "download";
  } catch {
    return "download";
  }
}

/** Brings in a model from a file on disk or from a link. */
export function ImportForm({
  modelType,
  setModelType,
  onImported,
}: {
  modelType: ModelType;
  setModelType: (t: ModelType) => void;
  onImported: () => void;
}) {
  const [path, setPath] = useState("");
  const [roles, setRoles] = useState<string[]>(["chat"]);
  const [keepOriginal, setKeepOriginal] = useState(false);
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ kind: "ok" | "err"; text: string } | null>(null);
  const ids = useId();
  const typeId = `${ids}-type`;
  const pathId = `${ids}-path`;
  const keepId = `${ids}-keep`;

  const isChat = modelType === "chat";
  const typeInfo = MODEL_TYPES.find((t) => t.value === modelType)!;
  const trimmed = path.trim();
  const isLink = /^https?:\/\//i.test(trimmed);

  const toggle = (role: string) =>
    setRoles((rs) => (rs.includes(role) ? rs.filter((r) => r !== role) : [...rs, role]));

  const submit = async (e: React.FormEvent) => {
    e.preventDefault();
    if (!trimmed || busy) return;
    setBusy(true);
    setMessage(null);
    try {
      if (isLink) {
        // A link -> queue it (the download manager verifies + auto-imports
        // once it lands, same as Discover's "Download & import").
        const filename = filenameFromUrl(trimmed);
        await enqueueDownload({
          url: trimmed,
          filename,
          model_type: modelType,
          roles: isChat ? roles : [],
        });
        setMessage({ kind: "ok", text: `Queued “${filename}” — see Downloads below.` });
      } else {
        const out = await importModel(trimmed, isChat ? roles : [], keepOriginal, modelType);
        setMessage({
          kind: "ok",
          text: out.already_present
            ? `Already imported as “${out.model.name}”.`
            : `Imported “${out.model.name}” — ${out.model.runtimes.join(", ") || "no runtime"}.`,
        });
      }
      setPath("");
      onImported();
    } catch (err) {
      setMessage({ kind: "err", text: humanize(err) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="card card--wide">
      <header className="card__head">
        <h2>Import a model</h2>
      </header>
      <form className="import" onSubmit={submit}>
        <div className="field">
          <span>
            <label htmlFor={typeId}>Type</label>
            <HelpHint area="models" setting="import-type" describes={typeId} />
          </span>
          <select
            id={typeId}
            value={modelType}
            onChange={(e) => setModelType(e.target.value as ModelType)}
          >
            {MODEL_TYPES.map((t) => (
              <option key={t.value} value={t.value}>
                {t.label} ({t.ext})
              </option>
            ))}
          </select>
        </div>

        <div className="field">
          <span>
            <label htmlFor={pathId}>Path to a {typeInfo.ext} file, or a download link</label>
            <HelpHint area="models" setting="import-path" describes={pathId} />
          </span>
          <input
            id={pathId}
            type="text"
            value={path}
            placeholder={
              isChat
                ? "E:\\downloads\\qwen2.5-coder-14b.Q4_K_M.gguf, or https://huggingface.co/…/resolve/main/…gguf"
                : "E:\\downloads\\sd_xl_base_1.0.safetensors, or a link"
            }
            onChange={(e) => setPath(e.target.value)}
            spellCheck={false}
          />
        </div>

        {isChat && (
          <div className="import__roles">
            {ROLES.map((r) => (
              <label key={r} className="chip">
                <input type="checkbox" checked={roles.includes(r)} onChange={() => toggle(r)} />
                {r}
              </label>
            ))}
          </div>
        )}

        {!isLink && (
          <span className="import__keep">
            <span className="chip">
              <input
                id={keepId}
                type="checkbox"
                checked={keepOriginal}
                onChange={(e) => setKeepOriginal(e.target.checked)}
              />
              <label htmlFor={keepId}>keep the original file (copy instead of move)</label>
            </span>
            <HelpHint area="models" setting="keep-original" describes={keepId} />
          </span>
        )}

        <button type="submit" className="btn btn--primary" disabled={busy || !trimmed}>
          {busy ? (isLink ? "Queuing…" : "Importing…") : isLink ? "Download & import" : "Import"}
        </button>
      </form>
      {message && <p className={message.kind === "ok" ? "import__ok" : "error-text"}>{message.text}</p>}
    </section>
  );
}
