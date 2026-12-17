// Expectations: what people expect of each other, and of teams, by a date.
// A switch between the open ones and the closed ones, then four sections,
// each only when it has rows: the ones that wait on the viewer's answer, the
// ones the viewer expects, the ones expected of the viewer, and everyone
// else's. Within a section a sub-expectation follows the one it serves.
//
// Expectations live in the team's service only. When it is not connected the
// list says so in one line.

import { useEffect, useMemo } from "react";
import { EXPECTATIONS_NEED_SERVICE, useDecisions } from "../state/store";
import { useOpenExpectation } from "../useNav";
import { EXPECTATIONS } from "../nav";
import { expectationSections } from "../lib/expectationList";
import { countText } from "../lib/text";
import { ExpectationRow } from "./ExpectationRow";
import { EmptyLine, FoldSection, onRowKeys, Toolbar } from "./ListParts";
import "./Expectations.css";

export function Expectations() {
  const list = useDecisions((s) => s.expectationList);
  const load = useDecisions((s) => s.loadExpectations);
  const me = useDecisions((s) => s.me?.login ?? null);
  const setDialog = useDecisions((s) => s.setDialog);
  const openExpectation = useOpenExpectation();

  useEffect(() => {
    void load();
  }, [load]);

  const sections = useMemo(() => expectationSections(list.items, me), [list.items, me]);
  const go = (id: string) => openExpectation(id, EXPECTATIONS);
  const closed = list.show === "closed";

  let body;
  if (list.unavailable) body = <EmptyLine>{EXPECTATIONS_NEED_SERVICE}</EmptyLine>;
  else if (list.error) body = <EmptyLine>{list.error}</EmptyLine>;
  else if (!list.loaded || (list.loading && list.items.length === 0)) body = <EmptyLine>Loading expectations…</EmptyLine>;
  else if (list.items.length === 0) body = <EmptyLine>{closed ? "No expectation is closed yet." : "No expectation is open."}</EmptyLine>;
  else {
    body = sections.map((section) => (
      <FoldSection key={section.key} title={section.title} count={section.rows.length} folded={false}>
        {section.rows.map(({ view, depth, parent }) => (
          <ExpectationRow key={view.expectation.id} view={view} me={me} onOpen={go} depth={depth} parent={parent} />
        ))}
      </FoldSection>
    ));
  }

  return (
    <section className="dl-screen" aria-label="Expectations" onKeyDown={onRowKeys}>
      <Toolbar
        actions={
          list.unavailable ? undefined : (
            <button type="button" className="btn" onClick={() => setDialog({ kind: "newExpectation" })}>
              New expectation
            </button>
          )
        }
      >
        <div className="seg ex-list__seg" role="group" aria-label="Which expectations">
          <button type="button" aria-pressed={!closed} onClick={() => void load("open")}>
            Open
          </button>
          <button type="button" aria-pressed={closed} onClick={() => void load("closed")}>
            Closed
          </button>
        </div>
        {list.loaded && !list.unavailable && !list.error && (
          <span className="dim">
            {countText(list.items.length, "expectation", "expectations")} {closed ? "closed" : "open"}
          </span>
        )}
      </Toolbar>
      {body}
    </section>
  );
}
