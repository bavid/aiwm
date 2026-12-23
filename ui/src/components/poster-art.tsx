import type { ReactNode } from "react";

const DOT_COLUMNS = 7;
const DOTS = Array.from({ length: DOT_COLUMNS * DOT_COLUMNS }, (_, i) => {
  const x = i % DOT_COLUMNS;
  const y = Math.floor(i / DOT_COLUMNS);
  const fromCentre = Math.hypot(x - 4.4, y - 3.4);
  return { cx: 50 + x * 50, cy: 90 + y * 46, r: 3 + Math.max(0, 17 - fromCentre * 5) };
});

export type PosterArt = "image" | "chat" | "video" | "voice" | "stories" | "train";

/** The flat pictures of the workspaces, on Home and on empty pages. Decoration
 *  only. */
export const POSTER_ART: Record<PosterArt, ReactNode> = {
  image: (
    <svg viewBox="0 0 600 800" preserveAspectRatio="xMidYMax slice" aria-hidden="true">
      <circle cx="410" cy="420" r="170" fill="#ffc629" />
      <path d="M0 620 190 400 340 560 450 460 600 610V800H0Z" fill="#c9331f" />
      <path d="M0 660 150 570 330 680 600 610V800H0Z" fill="#17131d" />
    </svg>
  ),
  chat: (
    <svg viewBox="310 40 500 340" preserveAspectRatio="xMaxYMax meet" aria-hidden="true">
      <path d="M470 60h300v170H590l-60 60v-60h-60z" fill="#fff0bd" />
      <path d="M330 210h210v110h-40v44l-46-44H330z" fill="#17131d" />
    </svg>
  ),
  video: (
    <svg viewBox="60 90 350 310" preserveAspectRatio="xMaxYMax meet" aria-hidden="true">
      <path d="M190 130 400 250 190 370Z" fill="#17131d" />
      <path d="M110 130 320 250 110 370Z" fill="#3c57d6" />
    </svg>
  ),
  voice: (
    <svg viewBox="0 60 400 330" preserveAspectRatio="xMidYMid meet" aria-hidden="true">
      <path
        d="M40 190v50M80 160v110M120 200v30M160 110v210M200 150v130M240 80v270M280 170v90M320 130v170M360 190v50"
        stroke="#17131d"
        strokeWidth="20"
      />
    </svg>
  ),
  stories: (
    <svg viewBox="60 90 350 310" preserveAspectRatio="xMaxYMax meet" aria-hidden="true">
      <path d="M170 150 390 100V400H170Z" fill="#1c7a4b" />
      <path d="M230 210 440 160V400H230Z" fill="#d9f7e6" />
    </svg>
  ),
  train: (
    <svg viewBox="0 60 400 330" preserveAspectRatio="xMidYMid meet" aria-hidden="true">
      <g fill="#17131d">
        {DOTS.map((dot) => (
          <circle key={`${dot.cx}-${dot.cy}`} {...dot} />
        ))}
      </g>
    </svg>
  ),
};
