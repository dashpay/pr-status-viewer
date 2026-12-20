// Where QA is put into the epic's page and the Roadmap (each category's
// heading, and "Test everything" in its toolbar), each with one line: the
// parts themselves are a chunk of their own (`Qa.tsx`), fetched when a page or
// the Roadmap shows, which keeps the web page's main chunk under 500 kB. When
// the chunk cannot be fetched, the epic's page says so in one line and the
// Roadmap shows no QA button; the rest of the page stays.
//
// `EpicQaLineLazy` is the one line of what QA has shown of an epic, for any
// screen that lists epics (the Goals cards): read `loadQaCoverage` once for
// the whole list and pass `load={false}`, or let each line read its own.
// `GoalQaLineLazy` (a category's line) and `StartQaOnGoalLazy` (its "Start
// QA") read nothing themselves either: the Goals screen reads everything in
// its area once.

import { lazy, Suspense, useId, type ReactElement } from "react";
import type { RoadmapArea } from "../types";
import type { QaProps } from "./Qa";

/** What shows in place of "QA" when its code could not be fetched. */
export const QA_NOT_LOADED = "This part of the page could not be loaded. Reload the page to see it.";

function NotLoaded(_: QaProps) {
  const titleId = useId();
  return (
    <section className="dl-section" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        QA
      </h3>
      <p className="dim ex-none" role="status">
        {QA_NOT_LOADED}
      </p>
    </section>
  );
}

function Nothing() {
  return null;
}

const load = () => import("./Qa");
const Section = lazy(() =>
  load().then(
    (m) => ({ default: m.Qa }),
    () => ({ default: NotLoaded }),
  ),
);
interface HeadingProps {
  category: string;
  title: string;
}
const Heading = lazy(() =>
  load().then(
    (m) => ({ default: m.CategoryQa as (props: HeadingProps) => ReactElement | null }),
    () => ({ default: Nothing as (props: HeadingProps) => ReactElement | null }),
  ),
);
interface EverythingProps {
  area?: RoadmapArea | null;
}
const Everything = lazy(() =>
  load().then(
    (m) => ({ default: m.TestEverything as (props: EverythingProps) => ReactElement | null }),
    () => ({ default: Nothing as (props: EverythingProps) => ReactElement | null }),
  ),
);
interface GoalLineProps {
  category: string | null;
  area?: RoadmapArea | null;
}
const GoalLine = lazy(() =>
  load().then(
    (m) => ({ default: m.GoalQaLine as (props: GoalLineProps) => ReactElement | null }),
    () => ({ default: Nothing as (props: GoalLineProps) => ReactElement | null }),
  ),
);
interface GoalStartProps {
  category: string;
  title: string;
  area?: RoadmapArea | null;
}
const GoalStart = lazy(() =>
  load().then(
    (m) => ({ default: m.StartQaOnGoal as (props: GoalStartProps) => ReactElement | null }),
    () => ({ default: Nothing as (props: GoalStartProps) => ReactElement | null }),
  ),
);
interface LineProps {
  epic: string;
  load?: boolean;
}
const Line = lazy(() =>
  load().then(
    (m) => ({ default: m.EpicQaLine as (props: LineProps) => ReactElement | null }),
    () => ({ default: Nothing as (props: LineProps) => ReactElement | null }),
  ),
);

/** "QA" on an epic's page: Start QA, where the latest run stands, and the latest result. */
export function QaOnEpic({ epic, title, closed }: { epic: string; title: string; closed: boolean }) {
  return (
    <Suspense fallback={null}>
      <Section scope={{ kind: "epic", epic }} title={title} closed={closed} />
    </Suspense>
  );
}

/** The "QA" button on a category's heading, with the category's QA in a dialog. */
export function QaOnCategory({ category, title }: { category: string; title: string }) {
  return (
    <Suspense fallback={null}>
      <Heading category={category} title={title} />
    </Suspense>
  );
}

/** "Test everything" in the Roadmap's and Goals' toolbars: QA of every open epic in `area` (every area when null). */
export function TestEverythingButton({ area = null }: EverythingProps) {
  return (
    <Suspense fallback={null}>
      <Everything area={area} />
    </Suspense>
  );
}

/** A goal's QA line ("QA on a local network: …"), from the Goals screen's one read of everything in `area`. */
export function GoalQaLineLazy({ category, area = null }: GoalLineProps) {
  return (
    <Suspense fallback={null}>
      <GoalLine category={category} area={area} />
    </Suspense>
  );
}

/** "Start QA" of a goal's category. */
export function StartQaOnGoalLazy({ category, title, area = null }: GoalStartProps) {
  return (
    <Suspense fallback={null}>
      <GoalStart category={category} title={title} area={area} />
    </Suspense>
  );
}

/** What QA has shown of one epic, as one line, for a card or a row. */
export function EpicQaLineLazy({ epic, load = true }: LineProps) {
  return (
    <Suspense fallback={null}>
      <Line epic={epic} load={load} />
    </Suspense>
  );
}
