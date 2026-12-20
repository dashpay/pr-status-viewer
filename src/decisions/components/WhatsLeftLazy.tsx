// Where "What's left?" is put into the epic's page and the Roadmap's
// category headings, each with one line: the parts themselves are a chunk
// of their own (`WhatsLeft.tsx`), fetched when a page or the Roadmap shows,
// which keeps the web page's main chunk under 500 kB. When the chunk cannot
// be fetched, the epic's page says so in one line and the headings show no
// button; the rest of the page stays.

import { lazy, Suspense, useId, type ReactElement } from "react";
import type { WhatsLeftProps } from "./WhatsLeft";

/** What shows in place of "What's left" when its code could not be fetched. */
export const WHATS_LEFT_NOT_LOADED = "This part of the page could not be loaded. Reload the page to see it.";

function NotLoaded(_: WhatsLeftProps) {
  const titleId = useId();
  return (
    <section className="dl-section" aria-labelledby={titleId}>
      <h3 className="dl-section__title" id={titleId}>
        What's left
      </h3>
      <p className="dim ex-none" role="status">
        {WHATS_LEFT_NOT_LOADED}
      </p>
    </section>
  );
}

const load = () => import("./WhatsLeft");
const Section = lazy(() =>
  load().then(
    (m) => ({ default: m.WhatsLeft }),
    () => ({ default: NotLoaded }),
  ),
);
interface HeadingProps {
  category: string;
  title: string;
}
function NoHeading(_: HeadingProps) {
  return null;
}
const Heading = lazy(() =>
  load().then(
    (m) => ({ default: m.CategoryWhatsLeft as (props: HeadingProps) => ReactElement | null }),
    () => ({ default: NoHeading }),
  ),
);

/** "What's left" on an epic's page. */
export function WhatsLeftOnEpic({ epic, closed }: { epic: string; closed: boolean }) {
  return (
    <Suspense fallback={null}>
      <Section scope={{ kind: "epic", epic }} closed={closed} />
    </Suspense>
  );
}

/** The "What's left?" button on a category's heading, with the category's answer in a dialog. */
export function WhatsLeftOnCategory({ category, title }: { category: string; title: string }) {
  return (
    <Suspense fallback={null}>
      <Heading category={category} title={title} />
    </Suspense>
  );
}
