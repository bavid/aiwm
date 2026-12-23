/** The stage before the first render: a flat picture of what will be there. */
export function EmptyStage({ kind }: { kind: "image" | "video" }) {
  return (
    <div className="stage-empty">
      {kind === "image" ? (
        <svg viewBox="0 0 1200 700" preserveAspectRatio="xMidYMax slice" aria-hidden="true">
          <circle cx="850" cy="330" r="190" fill="#ffc629" />
          <path d="M0 640 330 470 520 560 800 330 1200 560V700H0Z" fill="#c9331f" />
          <path d="M0 660 260 590 540 670 900 540 1200 620V700H0Z" fill="#17131d" />
        </svg>
      ) : (
        <svg viewBox="0 0 1200 700" preserveAspectRatio="xMaxYMax slice" aria-hidden="true">
          <path d="M690 170 1130 430 690 690Z" fill="#17131d" />
          <path d="M520 170 960 430 520 690Z" fill="#3c57d6" />
        </svg>
      )}
      <p>{kind === "image" ? "What do you want to see?" : "What should move?"}</p>
    </div>
  );
}
