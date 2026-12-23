import type { Model, RuntimeStatus } from "./ipc";

/** Which workspace colour a model wears, wherever it is drawn to scale. */
export type Tone = "chat" | "image" | "video" | "voice" | "neutral";

export function toneOf(model: Pick<Model, "roles"> | undefined): Tone {
  const roles: readonly string[] = model?.roles ?? [];
  if (roles.includes("base_video")) return "video";
  if (roles.includes("base_diffusion") || roles.includes("lora")) return "image";
  if (roles.some((r) => ["chat", "coding", "reasoning", "embedding"].includes(r))) return "chat";
  if (roles.some((r) => r.startsWith("voice") || r.startsWith("dia"))) return "voice";
  return "neutral";
}

export type CardBlock = { id: string; label: string; mb: number; tone: Tone };

export type CardMemory = {
  totalMb: number;
  /** Windows and every other program. */
  othersMb: number;
  /** What AIWM itself holds, one block per loaded model. */
  blocks: CardBlock[];
  freeMb: number;
};

const RUNTIME_NAMES: Record<string, string> = {
  comfyui: "ComfyUI",
  llamacpp: "llama.cpp",
  colibri: "Colibri",
  tts: "Voice engine",
};

/** Splits the card's memory into what AIWM holds and what it does not. A
 *  runtime's own figure can be an estimate above the live reading; then the
 *  estimate counts and nothing is left over for "others". */
export function cardMemory(
  gpu: { vram_total_mb: number; vram_used_mb: number },
  runtimes: RuntimeStatus[],
  models: Model[],
): CardMemory {
  const byId = new Map(models.map((m) => [m.id, m]));
  const blocks = runtimes.flatMap((rt): CardBlock[] => {
    if (rt.loaded_models.length === 0) {
      return rt.vram_used_mb > 0
        ? [{ id: rt.id, label: RUNTIME_NAMES[rt.id] ?? rt.id, mb: rt.vram_used_mb, tone: "neutral" }]
        : [];
    }
    return rt.loaded_models.map(({ model_id, vram_mb }) => ({
      id: model_id,
      label: byId.get(model_id)?.name ?? model_id,
      mb: vram_mb,
      tone: toneOf(byId.get(model_id)),
    }));
  });
  const own = blocks.reduce((sum, b) => sum + b.mb, 0);
  const othersMb = Math.max(0, gpu.vram_used_mb - own);
  return {
    totalMb: gpu.vram_total_mb,
    othersMb,
    blocks,
    freeMb: Math.max(0, gpu.vram_total_mb - othersMb - own),
  };
}

export type CardFit = {
  fits: boolean;
  /** Free afterwards, or how much is missing. */
  marginMb: number;
  /** Fits only once what AIWM has loaded now is put away. */
  needsRoom: boolean;
};

/** Whether a model fits: beside what is loaded, or -- failing that -- in its
 *  place. `budgetMb` is the limit from Settings; 0 means the whole card. */
export function fitOnCard(memory: CardMemory, needMb: number, budgetMb: number): CardFit {
  const own = memory.blocks.reduce((sum, b) => sum + b.mb, 0);
  const room = memory.totalMb - memory.othersMb;
  const limit = budgetMb > 0 ? Math.min(room, budgetMb) : room;
  if (needMb > limit) return { fits: false, marginMb: needMb - limit, needsRoom: false };
  const needsRoom = own > 0 && own + needMb > limit;
  return { fits: true, marginMb: room - needMb - (needsRoom ? 0 : own), needsRoom };
}
