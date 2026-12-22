import { useState } from "react";
import { Lightbox } from "../../components/Lightbox";
import { jobOutputUrl, type Job } from "../../lib/ipc";
import { promptOf } from "./studio-params";

const PAGE_SIZE = 24;

type Props = {
  kind: "image" | "video";
  jobs: Job[];
  port: number | null;
  selectedId: string | null;
  onSelect: (id: string) => void;
  onDelete: (id: string) => void;
};

/** A session's finished renders, paged, with a full-size viewer. */
export function Gallery({ kind, jobs, port, selectedId, onSelect, onDelete }: Props) {
  const [page, setPage] = useState(0);
  const [zoomed, setZoomed] = useState<number | null>(null);
  const pageCount = Math.max(1, Math.ceil(jobs.length / PAGE_SIZE));
  // Deleting can leave the current page past the end.
  const current = Math.min(page, pageCount - 1);
  const shown = jobs.slice(current * PAGE_SIZE, (current + 1) * PAGE_SIZE);
  const zoomedJob = zoomed === null ? undefined : shown[zoomed];

  return (
    <section className="card">
      <header className="card__head">
        <h2>Gallery</h2>
        <span className="card__sub numeric">{jobs.length}</span>
      </header>
      {jobs.length === 0 && (
        <p className="muted">
          {kind === "image" ? "Generated images show up here." : "Rendered clips show up here."}
        </p>
      )}
      <div className="gallery">
        {shown.map((job, i) => (
          <div key={job.id} className="gallery__item" data-selected={job.id === selectedId}>
            <button type="button" className="gallery__select" onClick={() => onSelect(job.id)}>
              {port !== null && <Thumbnail kind={kind} src={jobOutputUrl(port, job.id)} />}
              <span className="gallery__cap">{promptOf(job) || kind}</span>
            </button>
            <button
              type="button"
              className="gallery__zoom"
              aria-label={`Zoom this ${kind}`}
              onClick={() => setZoomed(i)}
            >
              ⤢
            </button>
            <button
              type="button"
              className="gallery__delete"
              aria-label={`Delete this ${kind}`}
              onClick={() => onDelete(job.id)}
            >
              ×
            </button>
          </div>
        ))}
      </div>
      {pageCount > 1 && (
        <div className="gallery__pager">
          <button
            type="button"
            className="chip"
            disabled={current === 0}
            onClick={() => setPage(current - 1)}
          >
            ← Prev
          </button>
          <span className="muted numeric">
            Page {current + 1} / {pageCount}
          </span>
          <button
            type="button"
            className="chip"
            disabled={current >= pageCount - 1}
            onClick={() => setPage(current + 1)}
          >
            Next →
          </button>
        </div>
      )}
      {zoomed !== null && zoomedJob && port !== null && (
        <Lightbox
          kind={kind}
          src={jobOutputUrl(port, zoomedJob.id)}
          caption={promptOf(zoomedJob)}
          onClose={() => setZoomed(null)}
          onPrev={zoomed > 0 ? () => setZoomed(zoomed - 1) : undefined}
          onNext={zoomed < shown.length - 1 ? () => setZoomed(zoomed + 1) : undefined}
        />
      )}
    </section>
  );
}

function Thumbnail({ kind, src }: { kind: "image" | "video"; src: string }) {
  if (kind === "image") return <img src={src} alt="" loading="lazy" />;
  return (
    <span className="gallery__clip">
      <video src={src} muted preload="metadata" playsInline />
      <span className="gallery__play" aria-hidden="true">
        ▶
      </span>
    </span>
  );
}
