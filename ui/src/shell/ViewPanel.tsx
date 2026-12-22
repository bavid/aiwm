import { useState, type ReactNode } from "react";
import { ViewActiveContext } from "../lib/hooks";

type Props = {
  isActive: boolean;
  children: ReactNode;
};

/** Holds one view. It is mounted the first time it is opened and stays mounted
 *  from then on -- only its visibility toggles -- so an unsent prompt or a
 *  half-filled form survives a look at another view. While hidden it stops
 *  polling (see `ViewActiveContext`). */
export function ViewPanel({ isActive, children }: Props) {
  const [isMounted, setIsMounted] = useState(isActive);
  if (isActive && !isMounted) setIsMounted(true);

  return (
    <div hidden={!isActive}>
      {isMounted && <ViewActiveContext value={isActive}>{children}</ViewActiveContext>}
    </div>
  );
}
