// Words for Slack nudges: core's own labels (`NudgeKind::label`,
// `NudgeState::label`, `QuietHours::describe`) and the plain sentences of
// the "Slack nudges" settings. A test reads core's file and fails when the
// labels differ.

import type { NudgeKind, NudgeRecord, NudgeState, QuietHours } from "../types";

/** Core's `NudgeKind::label`: why a nudge was sent. */
export const NUDGE_KIND_LABEL: Record<NudgeKind, string> = {
  welcome: "Welcome",
  arrived: "Waits on you",
  answerOverdue: "Answer overdue",
  dueSoon: "Due soon",
  overdue: "Late",
};

/** Core's `NudgeState::label`: where a nudge stands. */
export const NUDGE_STATE_LABEL: Record<NudgeState, string> = {
  sending: "Sending",
  sent: "Sent",
  failed: "Not sent",
  unreachable: "Slack could not reach you",
  unknown: "May have been sent",
};

/** Core's `SlackUserId`: `U` (or `W`) and then 2 to 23 capital letters and digits. */
const SLACK_MEMBER_ID = /^[UW][A-Z0-9]{2,23}$/;

/** One sentence when `text` is not a Slack member ID, as core reads one; null when it is, or when it is empty. */
export function slackMemberProblem(text: string): string | null {
  const id = text.trim();
  if (!id || SLACK_MEMBER_ID.test(id)) return null;
  return "That is not a Slack member ID. It starts with U and has only capital letters and digits, such as U012AB3CD.";
}

/** An hour of the day as the settings show it: `09:00`. */
export function hourText(hour: number): string {
  return `${String(hour).padStart(2, "0")}:00`;
}

/** Core's `QuietHours::describe`: "19:00 to 09:00, and at weekends". */
export function quietText(quiet: QuietHours): string {
  const hours = quiet.from === quiet.to ? "none at night" : `${hourText(quiet.from)} to ${hourText(quiet.to)}`;
  return quiet.weekends ? `${hours}, and at weekends` : hours;
}

/** What a nudge was about, as one short phrase: `E-7`, or "Nudges turned on" for a welcome. */
export function nudgeAboutText(record: NudgeRecord): string {
  if (!record.about) return "Nudges turned on";
  return record.about.kind === "expectation" ? record.about.expectation : record.about.question;
}

/** The time zone this computer is in, such as `Europe/Berlin`, or null when the browser does not say. */
export function localTimeZone(): string | null {
  try {
    const zone = Intl.DateTimeFormat().resolvedOptions().timeZone;
    return zone || null;
  } catch {
    return null;
  }
}

/** Shown when the team's service is not set up to send Slack messages. */
export const NUDGES_NOT_DELIVERED =
  "The team's service does not send Slack messages yet. You can set this up now; nothing is sent until its operator connects Slack.";

/** Under the switch: what a nudge is and when one comes. */
export const NUDGES_EXPLAINED =
  "A direct message in Slack when an expectation or a question lands on you, again when you have not answered for two days, when an expectation's date is three days away, and when it has passed. At most five a day, never in your quiet hours, and never twice for the same thing.";

/** Under the member ID. */
export const MEMBER_ID_HINT =
  "In Slack, open your profile, then the menu with three dots, then \"Copy member ID\". A welcome message goes there first, so you can see it is yours.";
