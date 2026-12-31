// The Decisions area in the main pane: Needs me, Expectations, Questions,
// Roadmap, Meetings, Goals, Team log, Inbox, Only on this Mac, or one decision, one expectation,
// one question, one epic or one meeting (on a phone, a full screen over the
// list it came from). Above
// it, what keeps the team's service from answering: signed out, not
// reachable, not set up. On the web page a signed-out visitor sees only the
// way to sign in.

import { lazy, Suspense, useCallback } from "react";
import { useDecisions } from "../state/store";
import { useGo, useOpenDecision, useOpenExpectation, useOpenQuestion, useScreen } from "../useNav";
import type { RecordRef } from "../types";
import { isPage, LIST_TITLE, type DecisionListScreen } from "../nav";
import { useIsPhone } from "../../lib/layout";
import { CONNECTION_LABEL } from "../lib/text";
import { NeedsMe } from "./NeedsMe";
import { Expectations } from "./Expectations";
import { ExpectationPage } from "./ExpectationPage";
import { AskedQuestions } from "./AskedQuestions";
import { QuestionPage } from "./QuestionPage";
import { Roadmap } from "./Roadmap";
import { EpicPage } from "./EpicPage";
import { Goals } from "./Goals";
import { TeamLog } from "./TeamLog";
import { Inbox } from "./Inbox";
import { DecisionPage } from "./DecisionPage";
import "./DecisionsArea.css";

// The Meetings screens load when first shown, apart from the rest of the area.
const Meetings = lazy(() => import("./Meetings").then((m) => ({ default: m.Meetings })));
const MeetingPage = lazy(() => import("./MeetingPage").then((m) => ({ default: m.MeetingPage })));

// Desktop only, and shown now and then.
const LocalDecisions = lazy(() => import("./LocalDecisions").then((m) => ({ default: m.LocalDecisions })));

/** What shows while a screen that loads on its own arrives. */
function Arriving() {
  return (
    <p className="dl-area__state" role="status" aria-busy="true">
      Loading…
    </p>
  );
}

export function DecisionsArea() {
  const screen = useScreen();
  const go = useGo();
  const openDecision = useOpenDecision();
  const openExpectation = useOpenExpectation();
  const openQuestion = useOpenQuestion();
  const isPhone = useIsPhone();
  const status = useDecisions((s) => s.status);
  const loadError = useDecisions((s) => s.loadError);
  const mode = useDecisions((s) => s.mode);
  const connection = useDecisions((s) => s.connection);
  const signInUrl = useDecisions((s) => s.signInUrl);
  const features = useDecisions((s) => s.features);
  const reload = useDecisions((s) => s.reload);
  const setDialog = useDecisions((s) => s.setDialog);

  const back = isPage(screen) ? screen.back : null;
  const onBack = useCallback(() => back && go(back), [back, go]);
  // What a page opens goes back to the list the page came from.
  const openFromPage = useCallback((id: string) => openDecision(id, back ?? undefined), [openDecision, back]);
  const openExpectationFromPage = useCallback((id: string) => openExpectation(id, back ?? undefined), [openExpectation, back]);
  const openQuestionFromPage = useCallback((id: string) => openQuestion(id, back ?? undefined), [openQuestion, back]);
  const openRecordFromPage = useCallback(
    (record: RecordRef) => {
      if (record.kind === "decision") openFromPage(record.id);
      else if (record.kind === "expectation") openExpectationFromPage(record.id);
      else openQuestionFromPage(record.id);
    },
    [openFromPage, openExpectationFromPage, openQuestionFromPage],
  );

  if (status === "loading") {
    return (
      <p className="dl-area__state" role="status" aria-busy="true">
        Loading decisions…
      </p>
    );
  }

  const signedOut = connection?.state === "signedOut";
  if (mode === "web" && (signedOut || (status === "error" && connection?.state !== "connected"))) {
    return (
      <div className="dl-area__pane">
        <section className="dl-area__card" aria-labelledby="dl-signin-title">
          <h2 className="dl-area__title" id="dl-signin-title">
            {signedOut ? "Sign in to see the team's decisions" : "The decisions service cannot be reached"}
          </h2>
          <p className="dl-area__text">{signedOut ? "Only the people on the team's list can read the register." : loadError}</p>
          <div className="dl-area__actions">
            {signedOut && signInUrl ? (
              <a className="btn primary" href={signInUrl}>
                Sign in with GitHub
              </a>
            ) : (
              <button type="button" className="btn primary" onClick={() => void reload()}>
                Try again
              </button>
            )}
          </div>
        </section>
      </div>
    );
  }

  if (status === "error") {
    return (
      <div className="dl-area__pane">
        <section className="dl-area__card" aria-labelledby="dl-error-title">
          <h2 className="dl-area__title" id="dl-error-title">
            <span className="dl-area__mark" aria-hidden="true">
              ⚠{" "}
            </span>
            Could not load your decisions
          </h2>
          <p className="dl-area__text selectable">{loadError}</p>
          <div className="dl-area__actions">
            <button type="button" className="btn primary" onClick={() => void reload()}>
              Try again
            </button>
            {features.connectionSettings && (
              <button type="button" className="btn" onClick={() => setDialog({ kind: "settings" })}>
                Settings
              </button>
            )}
          </div>
        </section>
      </div>
    );
  }

  const banner =
    mode === "app" && connection && connection.state !== "connected" ? (
      <div className="dl-area__banner" role="status">
        <span>
          <strong>Team register: {CONNECTION_LABEL[connection.state]}.</strong>{" "}
          {connection.message ?? "Decisions only on this Mac still show."}
        </span>
        {features.connectionSettings && (
          <button type="button" className="btn" onClick={() => setDialog({ kind: "settings" })}>
            Settings
          </button>
        )}
      </div>
    ) : null;

  const list = (s: DecisionListScreen) => {
    switch (s.kind) {
      case "needsMe":
        return <NeedsMe />;
      case "expectations":
        return features.expectations ? <Expectations /> : <NeedsMe />;
      case "questions":
        return features.questions ? <AskedQuestions /> : <NeedsMe />;
      case "roadmap":
        return features.roadmap ? <Roadmap /> : <NeedsMe />;
      case "meetings":
        return features.meetings ? (
          <Suspense fallback={<Arriving />}>
            <Meetings />
          </Suspense>
        ) : (
          <NeedsMe />
        );
      case "goals":
        return features.roadmap ? <Goals /> : <NeedsMe />;
      case "log":
        return <TeamLog />;
      case "inbox":
        return <Inbox />;
      case "local":
        return features.local && !isPhone ? (
          <Suspense fallback={<Arriving />}>
            <LocalDecisions />
          </Suspense>
        ) : (
          <NeedsMe />
        );
    }
  };

  if (isPage(screen)) {
    const page =
      screen.kind === "decision" ? (
        <DecisionPage key={screen.id} id={screen.id} backLabel={LIST_TITLE[screen.back.kind]} onBack={onBack} onOpenDecision={openFromPage} />
      ) : screen.kind === "question" ? (
        <QuestionPage key={screen.id} id={screen.id} backLabel={LIST_TITLE[screen.back.kind]} onBack={onBack} onOpenDecision={openFromPage} />
      ) : screen.kind === "meeting" ? (
        <Suspense fallback={<Arriving />}>
          <MeetingPage key={screen.id} id={screen.id} backLabel={LIST_TITLE[screen.back.kind]} onBack={onBack} onOpenRecord={openRecordFromPage} />
        </Suspense>
      ) : screen.kind === "epic" ? (
        <EpicPage
          key={screen.id}
          id={screen.id}
          backLabel={LIST_TITLE[screen.back.kind]}
          onBack={onBack}
          onOpenDecision={openFromPage}
          onOpenQuestion={openQuestionFromPage}
          onOpenExpectation={openExpectationFromPage}
        />
      ) : (
        <ExpectationPage
          key={screen.id}
          id={screen.id}
          backLabel={LIST_TITLE[screen.back.kind]}
          onBack={onBack}
          onOpenExpectation={openExpectationFromPage}
          onOpenDecision={openFromPage}
        />
      );
    if (isPhone) {
      return (
        <div className="dl-area">
          {banner}
          {list(screen.back)}
          {page}
        </div>
      );
    }
    return (
      <div className="dl-area">
        {banner}
        {page}
      </div>
    );
  }
  return (
    <div className="dl-area">
      {banner}
      {list(screen)}
    </div>
  );
}
