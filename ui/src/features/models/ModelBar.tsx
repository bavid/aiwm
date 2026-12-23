import { useId, useState } from "react";
import { HelpHint } from "../../components/HelpHint";
import { toneOf } from "../../lib/card-memory";
import type { Benchmark, Model } from "../../lib/ipc";
import { formatGB, formatGiB } from "../../lib/units";
import { useCardPreview } from "../../shell/card-preview";
import { NameCell, RoleCell, ScoreCell, TagCell, UpgradeCell } from "./library-cells";
import { modelFacts } from "./library-groups";
import { DeleteButton } from "./StoragePanel";

/** Roles are the user's call only for files that can hold a conversation;
 *  image and video models have theirs from the import. */
const canEditRoles = (m: Model): boolean =>
  m.format === "gguf" && !m.roles.some((r) => r === "base_diffusion" || r === "base_video");

type Props = {
  model: Model;
  /** The card's memory, and how much of it the full width of a bar stands for. */
  cardMb: number;
  scaleMb: number;
  bench: Benchmark | undefined;
  tags: string[];
  isPinned: boolean;
  isTesting: boolean;
  isChecking: boolean;
  onTogglePin: () => void;
};

/** One installed model as a bar drawn to scale against the card. Opening it
 *  shows everything that can be changed. */
export function ModelBar({
  model,
  cardMb,
  scaleMb,
  bench,
  tags,
  isPinned,
  isTesting,
  isChecking,
  onTogglePin,
}: Props) {
  const [isOpen, setIsOpen] = useState(false);
  const [isPointedAt, setIsPointedAt] = useState(false);
  // Also clears it when the row goes away or another page opens.
  useCardPreview(isPointedAt ? model : null);
  const detailsId = useId();
  const needMb = model.vram_estimate_mb;
  const share = (mb: number) => `calc((100% - var(--pin)) * ${mb / scaleMb})`;
  const overMb = needMb === null ? 0 : Math.max(0, needMb - cardMb);

  return (
    <li
      className="mbar"
      data-tone={toneOf(model)}
      onPointerEnter={() => setIsPointedAt(true)}
      onPointerLeave={() => setIsPointedAt(false)}
      onFocus={() => setIsPointedAt(true)}
      onBlur={() => setIsPointedAt(false)}
    >
      <div className="mbar__row">
        {needMb !== null && (
          <span className="mbar__fill" style={{ width: share(Math.min(needMb, cardMb)) }} />
        )}
        {overMb > 0 && (
          <span className="mbar__over" style={{ left: share(cardMb), width: share(overMb) }} />
        )}
        <button
          type="button"
          className="mbar__open"
          aria-expanded={isOpen}
          aria-controls={detailsId}
          title={model.file_path}
          onClick={() => setIsOpen(!isOpen)}
        >
          <span className="mbar__name">{model.name}</span>
          <span className="mbar__need numeric">
            {needMb === null ? `${formatGB(model.size_bytes)} file` : `needs ${formatGiB(needMb)}`}
            {bench?.gen_tps != null && ` · ${bench.gen_tps.toFixed(0)} tokens/s`}
          </span>
        </button>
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
      </div>

      {isOpen && (
        <div id={detailsId} className="mbar__details">
          <div>
            <NameCell modelId={model.id} name={model.name} />
            <p className="muted">
              {[modelFacts(model), `${formatGB(model.size_bytes)} on disk`]
                .filter(Boolean)
                .join(" · ")}
            </p>
          </div>
          <dl>
            <dt>
              Memory needed <HelpHint area="models" setting="vram-estimate" />
            </dt>
            <dd className="numeric">{needMb === null ? "not known yet" : formatGiB(needMb)}</dd>
            <dt>
              Score <HelpHint area="models" setting="score" />
            </dt>
            <dd>
              <ScoreCell model={model} bench={bench} testing={isTesting} />
            </dd>
            <dt>
              Used for <HelpHint area="models" setting="roles" />
            </dt>
            <dd>
              <RoleCell modelId={model.id} roles={model.roles} editable={canEditRoles(model)} />
            </dd>
            <dt>Tags</dt>
            <dd>
              <TagCell modelId={model.id} tags={tags} />
            </dd>
          </dl>
          <div className="mbar__actions">
            <UpgradeCell model={model} checking={isChecking} />
            <HelpHint area="models" setting="better" />
            <DeleteButton model={model} />
          </div>
        </div>
      )}
    </li>
  );
}
