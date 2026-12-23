import { useId, useState, type ReactNode } from "react";
import { browseForImage } from "../../lib/browse";
import { jobOutputUrl, type Job, type Model } from "../../lib/ipc";
import { promptOf, type SourceImage } from "./studio-params";

/** Renders the `?` for a control, given its id. The studio passes in the hint
 *  element itself, so `scripts/check-help.mjs` can verify its literal props. */
type Hint = (controlId: string) => ReactNode;

const CAPTION_LENGTH = 48;

export function SourceImageField({
  legend,
  noneLabel,
  placeholder,
  thumbnailAlt,
  value,
  onChange,
  images,
  port,
  hint,
  children,
}: {
  legend: string;
  noneLabel: string;
  placeholder: string;
  thumbnailAlt: string;
  value: SourceImage;
  onChange: (next: SourceImage) => void;
  images: Job[];
  port: number | null;
  hint: Hint;
  children?: ReactNode;
}) {
  const jobSelectId = useId();
  const [pickerError, setPickerError] = useState<string | null>(null);
  const browse = () => {
    setPickerError(null);
    void browseForImage((path) => onChange({ ...value, path })).then(setPickerError);
  };

  return (
    <fieldset className="source-image">
      <legend>{legend}</legend>
      <div className="field">
        <span>
          <label htmlFor={jobSelectId}>A finished image</label>
          {hint(jobSelectId)}
        </span>
        <select
          id={jobSelectId}
          value={value.jobId ?? ""}
          onChange={(e) => onChange({ ...value, jobId: e.target.value || null })}
        >
          <option value="">{noneLabel}</option>
          {images.map((job) => (
            <option key={job.id} value={job.id}>
              {promptOf(job).slice(0, CAPTION_LENGTH) || job.id}
            </option>
          ))}
        </select>
      </div>
      <label className="field">
        <span>…or an image file</span>
        <div className="source-image__file">
          <input
            type="text"
            value={value.path}
            onChange={(e) => onChange({ ...value, path: e.target.value })}
            placeholder={placeholder}
            spellCheck={false}
          />
          <button type="button" className="chip" onClick={browse}>
            Browse…
          </button>
        </div>
      </label>
      {pickerError && <p className="error-text">{pickerError}</p>}
      {value.jobId && !value.path.trim() && port !== null && (
        <img
          className="source-image__thumb"
          src={jobOutputUrl(port, value.jobId)}
          alt={thumbnailAlt}
          loading="lazy"
        />
      )}
      {children}
    </fieldset>
  );
}

export function SizePresets({
  presets,
  width,
  height,
  onChange,
}: {
  presets: { label: string; w: number; h: number }[];
  width: number;
  height: number;
  onChange: (width: number, height: number) => void;
}) {
  return (
    <div className="studio__sizes" role="group" aria-label="Size">
      {presets.map((p) => (
        <button
          key={p.label}
          type="button"
          className="chip"
          aria-pressed={width === p.w && height === p.h}
          onClick={() => onChange(p.w, p.h)}
        >
          {p.label}
        </button>
      ))}
      <button
        type="button"
        className="chip"
        aria-label="Swap width and height"
        onClick={() => onChange(height, width)}
      >
        <span aria-hidden="true">↔</span>
      </button>
    </div>
  );
}

export function SeedField({
  value,
  onChange,
  hint,
}: {
  value: string;
  onChange: (digits: string) => void;
  hint: Hint;
}) {
  const id = useId();
  return (
    <div className="field">
      <span>
        <label htmlFor={id}>Seed</label>
        {hint(id)}
      </span>
      <input
        id={id}
        type="text"
        inputMode="numeric"
        value={value}
        onChange={(e) => onChange(e.target.value.replace(/[^\d]/g, ""))}
        placeholder="random"
        spellCheck={false}
      />
    </div>
  );
}

export function ModelField({
  value,
  onChange,
  models,
  hint,
}: {
  value: string;
  onChange: (id: string) => void;
  models: Model[];
  hint: Hint;
}) {
  const id = useId();
  return (
    <div className="field">
      <span>
        <label htmlFor={id}>Model</label>
        {hint(id)}
      </span>
      <select id={id} value={value} onChange={(e) => onChange(e.target.value)}>
        <option value="auto">Auto (most-recently-used)</option>
        {models.map((m) => (
          <option key={m.id} value={m.id}>
            {m.name}
          </option>
        ))}
      </select>
    </div>
  );
}
