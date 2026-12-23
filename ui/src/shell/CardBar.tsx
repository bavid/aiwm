import { useContext, type CSSProperties } from "react";
import { cardMemory, fitOnCard, toneOf } from "../lib/card-memory";
import { useAbout, useModels, useRuntimes, useTelemetry } from "../lib/hooks";
import { formatGiB } from "../lib/units";
import { CardPreviewContext } from "./card-preview";
import "./card-bar.css";

/** The graphics card, to scale, along the bottom of every page: what is on it,
 *  what is free, and -- while a page points at a model -- how that one fits. */
export function CardBar() {
  const { telemetry } = useTelemetry();
  const { data: runtimes } = useRuntimes();
  const { data: models } = useModels();
  const about = useAbout();
  const preview = useContext(CardPreviewContext);
  const gpu = telemetry?.gpu;
  const offline = about?.offline_mode ? " · offline mode" : "";

  if (gpu?.state !== "available") {
    return (
      <footer className="cardbar" aria-label="Graphics card">
        <div className="cardbar__name">
          <b>Graphics card</b>
          <span>{gpu ? "no live readings" : "reading…"}{offline}</span>
        </div>
        {gpu && <p className="cardbar__reason">{gpu.reason}</p>}
      </footer>
    );
  }

  const memory = cardMemory(gpu, runtimes ?? [], models ?? []);
  const share = (mb: number): CSSProperties => ({ width: `${(mb / memory.totalMb) * 100}%` });
  const needMb = preview?.vram_estimate_mb ?? null;
  const isLoaded = memory.blocks.some((b) => b.id === preview?.id);
  const planned = preview && needMb !== null && !isLoaded ? { model: preview, needMb } : null;
  const fit = planned && fitOnCard(memory, planned.needMb, about?.vram_budget_mb ?? 0);

  return (
    <footer className="cardbar" aria-label="Graphics card">
      <div className="cardbar__name">
        <b>{gpu.name.replace(/^NVIDIA\s+(GeForce\s+)?/i, "")}</b>
        <span className="numeric">
          {gpu.temperature_c}°C · {gpu.utilization_pct}% busy{offline}
        </span>
      </div>
      <div className="cardbar__tank">
        {memory.othersMb > 0 && (
          <Block
            label="Windows"
            detail={formatGiB(memory.othersMb)}
            title={`Windows and other programs, ${formatGiB(memory.othersMb)}`}
            style={share(memory.othersMb)}
          />
        )}
        {(!fit || (fit.fits && !fit.needsRoom)) &&
          memory.blocks.map((b) => (
            <Block
              key={b.id}
              tone={b.tone}
              label={b.label}
              detail={`${formatGiB(b.mb)} loaded`}
              style={share(b.mb)}
            />
          ))}
        {planned && fit && (
          <Block
            isPlanned
            tone={toneOf(planned.model)}
            label={planned.model.name}
            detail={`${formatGiB(planned.needMb)} ${fit.fits ? "if you load it" : "does not fit"}`}
            style={share(Math.min(planned.needMb, memory.totalMb - memory.othersMb))}
          />
        )}
      </div>
      <div className="cardbar__free numeric">
        <b data-short={fit ? !fit.fits : undefined}>
          {fit
            ? `${formatGiB(fit.marginMb)} ${fit.fits ? "free" : "short"}`
            : `${formatGiB(memory.freeMb)} free`}
        </b>
        <span>
          {fit?.needsRoom
            ? "once the rest is unloaded"
            : `of ${formatGiB(memory.totalMb)}`}
        </span>
      </div>
    </footer>
  );
}

function Block({
  label,
  detail,
  tone,
  isPlanned = false,
  title,
  style,
}: {
  label: string;
  detail: string;
  /** Left out: memory AIWM does not control. */
  tone?: string;
  isPlanned?: boolean;
  title?: string;
  style: CSSProperties;
}) {
  return (
    <div
      className="cardbar__block"
      data-tone={tone}
      data-planned={isPlanned}
      title={title ?? `${label}, ${detail}`}
      style={style}
    >
      <b>{label}</b>
      <span className="numeric">{detail}</span>
    </div>
  );
}
