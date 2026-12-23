import type { ReactNode } from "react";
import { POSTER_ART, type PosterArt } from "./poster-art";
import "./poster.css";

/** What a workspace shows before there is anything of the user's to show: its
 *  colour, its picture, one line of large type and what to do first. */
export function Poster({
  art,
  title,
  children,
}: {
  art: PosterArt;
  title: string;
  children?: ReactNode;
}) {
  return (
    <div className="poster" data-art={art}>
      {POSTER_ART[art]}
      <p className="poster__title">{title}</p>
      {children && <div className="poster__text">{children}</div>}
    </div>
  );
}
