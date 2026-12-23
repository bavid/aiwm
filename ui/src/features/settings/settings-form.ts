import type { AppConfig, ConfigUpdate } from "../../lib/ipc";

/** What the Settings form edits: the config, minus what it cannot change. */
export type SettingsForm = ConfigUpdate;

/** What a section of the form gets to work with. */
export type SectionProps = {
  form: SettingsForm;
  /** Replaces whole top-level fields; `patchIn` changes part of a group. */
  patch: (next: Partial<SettingsForm>) => void;
};

const orEmpty = (v: string | null): string => v ?? "";

export const toForm = (c: AppConfig): SettingsForm => ({
  store_path: c.store_path,
  offline_mode: c.offline_mode,
  vram_budget_mb: c.vram_budget_mb,
  llama: { ...c.llama },
  comfyui: { ...c.comfyui },
  models: { ...c.models },
  paths: {
    outputs_path: orEmpty(c.paths.outputs_path),
    runtimes_path: orEmpty(c.paths.runtimes_path),
    cache_path: orEmpty(c.paths.cache_path),
    datasets_path: orEmpty(c.paths.datasets_path),
    training_path: orEmpty(c.paths.training_path),
  },
  retention: { ...c.retention },
  civitai: { ...c.civitai },
});

/** Both sides come from {@link toForm}, so their keys are in the same order. */
export const isSameForm = (a: SettingsForm, b: SettingsForm): boolean =>
  JSON.stringify(a) === JSON.stringify(b);

/** Parse a number input, treating an empty / bad value as 0. Integer unless
 *  `allowFloat`. */
export function numeric(raw: string, allowFloat = false): number {
  const n = Number(raw);
  if (!Number.isFinite(n) || n < 0) return 0;
  return allowFloat ? n : Math.floor(n);
}
