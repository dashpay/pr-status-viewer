// Where QA is put into the epic's page and the Roadmap (each category's
// heading, and "Test everything" in its toolbar), each with one line: the
// parts themselves are a chunk of their own (`Qa.tsx`), fetched when a page or
// the Roadmap shows, which keeps the web page's main chunk under 500 kB. When
// the chunk cannot be fetched, the epic's page says so in one line and the
// Roadmap shows no QA button; the rest of the page stays.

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

/** "Test everything" in the Roadmap's toolbar: QA of every open epic in `area` (every area when null). */
export function TestEverythingButton({ area = null }: EverythingProps) {
  return (
    <Suspense fallback={null}>
      <Everything area={area} />
    </Suspense>
  );
}
