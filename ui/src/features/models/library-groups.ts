import type { Model } from "../../lib/ipc";

export type LibraryGroup = { label: string; models: Model[] };

const LANGUAGE_ROLES = ["chat", "coding", "reasoning", "embedding"];

/** First match wins, in the order the library shows them. */
const GROUPS: { label: string; matches: (m: Model) => boolean }[] = [
  { label: "Language", matches: (m) => m.roles.some((r) => LANGUAGE_ROLES.includes(r)) },
  { label: "Image", matches: (m) => m.roles.includes("base_diffusion") },
  { label: "Video", matches: (m) => m.roles.includes("base_video") },
  { label: "LoRAs", matches: (m) => m.roles.includes("lora") },
  { label: "Supporting files", matches: () => true },
];

/** Sorts models into groups by what they are for; empty groups are left out.
 *  Inside a group pinned ones come first, otherwise the order is kept. */
export function groupModels(models: Model[], isPinned: (id: string) => boolean): LibraryGroup[] {
  const labelOf = (m: Model) => GROUPS.find((g) => g.matches(m))?.label;
  return GROUPS.map(({ label }) => ({
    label,
    models: models
      .filter((m) => labelOf(m) === label)
      .sort((a, b) => Number(isPinned(b.id)) - Number(isPinned(a.id))),
  })).filter((g) => g.models.length > 0);
}

/** Whether a model is what the user is looking for: every word has to appear
 *  in its name, family, quantisation, roles or tags. */
export function matchesSearch(model: Model, tags: string[], query: string): boolean {
  const text = [model.name, model.family, model.arch, model.quant, ...model.roles, ...tags]
    .filter(Boolean)
    .join(" ")
    .toLowerCase();
  return query
    .toLowerCase()
    .split(/\s+/)
    .every((word) => text.includes(word));
}

const paramCount = (n: number) =>
  n >= 1e9 ? `${(n / 1e9).toFixed(1)} B` : `${(n / 1e6).toFixed(0)} M`;

/** The facts under a model's name; what is unknown is simply not there. */
export function modelFacts(m: Model): string {
  return [
    m.family ?? m.arch,
    m.quant,
    m.param_count != null && `${paramCount(m.param_count)} params`,
    m.ctx_max != null &&
      `${m.ctx_max >= 1024 ? `${Math.round(m.ctx_max / 1024)}K` : m.ctx_max} context`,
    m.runtimes.join(", "),
  ]
    .filter(Boolean)
    .join(" · ");
}
