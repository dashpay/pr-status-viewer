// Dev aid: opens the UI state the query asks for (see devParams.ts) once the
// first snapshot is in, so a headless screenshot can show it. Mounted only in
// a development build (main.tsx); renders nothing unless asked.

import { useEffect, useRef, useState } from "react";
import { useApp } from "../state/store";
import { allPrs } from "../lib/select";
import { MergeDialog } from "../components/table/MergeDialog";
import { SelfReviewDialog } from "../components/table/SelfReviewDialog";
import { AddProjectDialog } from "../components/projects/AddProjectDialog";
import { FollowPicker } from "../components/projects/FollowPicker";
import { TrackContributorDialog } from "../components/people/TrackContributorDialog";
import { devParam } from "./devParams";

/** An iPhone 15's safe-area insets, in each orientation. */
const SAFE_AREAS: Record<string, Record<string, number>> = {
  portrait: { top: 59, right: 0, bottom: 34, left: 0 },
  landscape: { top: 0, right: 59, bottom: 21, left: 59 },
};

export function DevStates() {
  const snapshot = useApp((s) => s.snapshot);
  const config = useApp((s) => s.config);
  const toggleExpanded = useApp((s) => s.toggleExpanded);
  const setPaletteOpen = useApp((s) => s.setPaletteOpen);
  const setT3RemoteOpen = useApp((s) => s.setT3RemoteOpen);
  const [sheet, setSheet] = useState(() => devParam("sheet"));
  const applied = useRef(false);
  const detail = devParam("detail");
  const pr = detail && snapshot ? allPrs(snapshot).find((p) => String(p.number) === detail) : undefined;

  // Chrome has no notch: `?safeArea=portrait|landscape` fakes an iPhone's insets.
  useEffect(() => {
    const inset = SAFE_AREAS[devParam("safeArea") ?? ""];
    if (!inset) return;
    const root = document.documentElement;
    for (const [edge, px] of Object.entries(inset)) root.style.setProperty(`--safe-${edge}`, `${px}px`);
  }, []);

  useEffect(() => {
    if (applied.current || !snapshot) return;
    applied.current = true;
    if (pr) toggleExpanded(pr.id);
    if (devParam("palette") === "1") setPaletteOpen(true);
    if (sheet === "t3") setT3RemoteOpen(true);
  }, [snapshot, pr, sheet, toggleExpanded, setPaletteOpen, setT3RemoteOpen]);

  if (!snapshot || !sheet) return null;
  const close = () => setSheet(undefined);
  switch (sheet) {
    case "merge":
      return pr ? <MergeDialog pr={pr} onClose={close} /> : null;
    case "selfReview":
      return pr ? <SelfReviewDialog pr={pr} onClose={close} /> : null;
    case "add":
      return <AddProjectDialog onClose={close} />;
    case "track":
      return <TrackContributorDialog onClose={close} />;
    case "follow":
      return config?.projects[0] ? <FollowPicker repo={config.projects[0]} onClose={close} /> : null;
    default:
      return null;
  }
}
