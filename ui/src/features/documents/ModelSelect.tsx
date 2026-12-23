import { useEffect } from "react";
import { useDocScores, useModels } from "../../lib/hooks";

type Props = {
  id: string;
  templateId: string;
  value: string;
  onChange: (modelId: string) => void;
};

/** The language models of the library, the best on this template first. */
export function ModelSelect({ id, templateId, value, onChange }: Props) {
  const { data: models } = useModels();
  const { data: scores } = useDocScores(templateId);
  const readers = (models ?? []).filter((m) => m.format === "gguf");
  const best = scores?.find((s) => readers.some((m) => m.id === s.model_id))?.model_id;
  const own = readers.find((m) => m.roles.includes("document"))?.id;
  const preferred = best ?? own ?? readers[0]?.id ?? "";
  const isKnown = readers.some((m) => m.id === value);

  useEffect(() => {
    if (!isKnown && preferred && scores) onChange(preferred);
  }, [isKnown, preferred, scores, onChange]);

  if (models && readers.length === 0) {
    return (
      <p className="muted" id={id}>
        No language model in the library. Get one on the Models page.
      </p>
    );
  }
  return (
    <select id={id} value={value} onChange={(e) => onChange(e.target.value)}>
      {readers.map((m) => (
        <option key={m.id} value={m.id}>
          {m.name}
          {m.id === best ? " (best so far)" : ""}
        </option>
      ))}
    </select>
  );
}
