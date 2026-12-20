// Made-up decisions for the mock backend: every status, every importance
// level and every kind of link; graded and not; one where the author and the
// grader disagree, one with a grading out of date, one restricted, one
// deferred, one with actions waiting for confirmation, one with actions
// running; answers by other people for the team log; inbox drafts; goals.
// Pull request numbers match the mock pull requests in `src/mock/snapshot.ts`
// where the decision page should draw them as rows.

import type {
  Action,
  Decision,
  DecisionOption,
  Device,
  Event,
  EventKind,
  GoalsView,
  Grading,
  InboxDraft,
  Link,
  LinkTarget,
  NewDecision,
  OptionEffort,
  OptionGrade,
  Person,
  ReadAt,
  Status,
} from "../types";

export const MOCK_VIEWER = "QuantumExplorer";
export const MOCK_ADDRESS = "https://decisions.example.org";
export const MOCK_COMPUTER = "Sam's Mac Studio";
/** The mock computer's two grading models: the app's defaults. */
export const MOCK_TOP_MODEL = "claude-fable-5-2";
export const MOCK_STANDARD_MODEL = "claude-opus-5-5";

const HOUR = 3_600_000;
const SHA_A = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const SHA_B = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const SHA_C = "cccccccccccccccccccccccccccccccccccccccc";
const SHA_D = "dddddddddddddddddddddddddddddddddddddddd";

export interface MockData {
  decisions: Decision[];
  actions: Action[];
  events: Event[];
  drafts: InboxDraft[];
  goals: Omit<GoalsView, "topDecisions">;
  people: Person[];
  devices: Device[];
}

export function mockData(now: number): MockData {
  const at = (hours: number) => new Date(now + hours * HOUR).toISOString();

  const option = (
    id: string,
    title: string,
    whatItMeans: string,
    whatHappensNext: string,
    effort: OptionEffort,
    pros: string[] = [],
    cons: string[] = [],
    extra: Partial<DecisionOption> = {},
  ): DecisionOption => ({
    id,
    title,
    whatItMeans,
    pros,
    cons,
    whatHappensNext,
    effort,
    canBeUndone: true,
    source: "filer",
    ...extra,
  });

  const grade = (option: string, s: [number, number, number, number, number, number], pros: string[], cons: string[]): OptionGrade => ({
    option,
    scores: { fit: s[0], safety: s[1], undo: s[2], effort: s[3], speed: s[4], rules: s[5] },
    pros,
    cons,
  });

  const grading = (
    hoursAgo: number,
    grades: OptionGrade[],
    pick: [string, string],
    readAt: ReadAt[],
    extra: Partial<Grading["report"]> = {},
    effort: Grading["effort"] = "high",
  ): Grading => ({
    report: {
      grades,
      addedOptions: [],
      pick: { option: pick[0], reason: pick[1] },
      confidence: "high",
      verified: [],
      unverified: [],
      wouldChangeMind: [],
      conflicts: [],
      proposedLevel: "medium",
      proposedCannotBeUndone: false,
      ...extra,
    },
    model: MOCK_TOP_MODEL,
    effort,
    readAt,
    thread: `thr_grade_${Math.round(hoursAgo * 7) + grades.length}`,
    gradedAt: at(-hoursAgo),
  });

  let linkNo = 0;
  const link = (target: LinkTarget, extra: Partial<Link> = {}): Link => ({
    id: String(++linkNo),
    target,
    direction: "blocks",
    onChoice: [],
    addedBy: MOCK_VIEWER,
    ...extra,
  });
  const pr = (number: number, head: string | null = null, repo = "dashpay/platform"): LinkTarget => ({
    kind: "pullRequest",
    repo,
    number,
    observed: head ? { state: "open", head, observedAt: at(-1) } : null,
  });

  const base = (
    id: string,
    question: string,
    whyItMatters: string,
    status: Status,
    createdHoursAgo: number,
    rest: Partial<Decision>,
  ): Decision => {
    linkNo = 0;
    return {
      id,
      question,
      whyItMatters,
      decider: MOCK_VIEWER,
      filedBy: { login: MOCK_VIEWER, thread: null },
      project: "dashpay/platform",
      area: null,
      importance: { level: "low", overridden: null },
      cannotBeUndone: false,
      gradingDepth: "full",
      options: [],
      authorPick: null,
      links: [],
      linkedDecisions: [],
      readAt: [],
      dueAt: null,
      visibility: "team",
      status,
      outcome: null,
      grading: null,
      version: 3,
      createdAt: at(-createdHoursAgo),
      updatedAt: at(-Math.min(createdHoursAgo, 2)),
      ...rest,
    };
  };

  const withLinks = (d: Decision, links: Link[]): Decision => ({ ...d, links });

  // --- Needs you -----------------------------------------------------------

  const d12ReadAt: ReadAt[] = [
    { kind: "commit", repo: "dashpay/platform", commit: SHA_A },
    { kind: "pullRequest", repo: "dashpay/platform", number: 6022, head: SHA_B },
  ];
  const d12 = withLinks(
    base(
      "D-12",
      "Should the SDK's fetch call be renamed before 5.2?",
      "Two pull requests build on the name. After 5.2 ships it can only change in 6.0.",
      { state: "needsYou" },
      26,
      {
        filedBy: { login: MOCK_VIEWER, thread: "thr_8f2c" },
        area: "sdk",
        options: [
          option("A", "Keep the old name", "Keep the old name.", "Both pull requests are closed.", "none", ["No caller has to change."], ["The name stays misleading."]),
          option("B", "Rename it now", "Rename it now.", "The rename lands and both pull requests rebase.", "small", ["The name says what the call does."], ["Callers need a one-line change."]),
          option("C", "Decide after the release is cut", "Leave the name as it is until 5.2 ships, then choose.", "The decision is deferred until the 5.2 release.", "none", [], [], { source: "grader" }),
        ],
        authorPick: { option: "A", reason: "Renaming this close to the release is a risk." },
        linkedDecisions: ["D-9"],
        readAt: d12ReadAt,
        dueAt: at(14 * 24),
        version: 4,
        grading: grading(
          20,
          [
            grade("A", [6, 9, 9, 10, 3, 8], ["Nothing changes, so nothing can break."], ["The two pull requests stay blocked."]),
            grade("B", [9, 8, 7, 7, 9, 9], ["It frees both pull requests this week."], ["Callers of the old name need a one-line change."]),
            grade("C", [7, 8, 9, 8, 5, 8], ["It keeps the choice open until the release is cut."], ["The blocked work waits two more weeks."]),
          ],
          ["B", "The rename is small, it can be undone, and it frees two pull requests now."],
          d12ReadAt,
          {
            addedOptions: [
              {
                id: "C",
                title: "Decide after the release is cut",
                whatItMeans: "Leave the name as it is until 5.2 ships, then choose.",
                whatHappensNext: "The decision is deferred until the 5.2 release.",
                effort: "none",
                canBeUndone: true,
              },
            ],
            verified: [
              {
                fact: "The old name is used in 14 places, all inside packages/rs-sdk.",
                links: [`https://github.com/dashpay/platform/blob/${SHA_A}/packages/rs-sdk/src/lib.rs#L40`],
              },
            ],
            unverified: ["Could not check: that no application outside the repository uses the old name."],
            wouldChangeMind: ["A published application that calls the old name and cannot be updated."],
            conflicts: [{ decision: "D-9", explanation: "D-9 chose to keep every public name until 6.0, so one of the two has to give." }],
            proposedLevel: "high",
          },
        ),
      },
    ),
    [],
  );
  linkNo = 0;
  d12.links = [
    link(pr(6022, SHA_B)),
    link({ kind: "thread", thread: "thr_8f2c" }, { onChoice: [{ option: "B", effect: { do: "run", text: "Rebase onto the rename first." } }] }),
    link(
      {
        kind: "work",
        brief: {
          title: "Rename the SDK fetch call",
          t3Project: "/Users/sam/src/platform",
          baseBranch: "v5.2-dev",
          provider: "claudeAgent_cliproxy",
          model: "claude-fable-5-2",
          effort: "high",
          prompt: "Rename the call and its 14 uses, then open a pull request.",
        },
        started: null,
      },
      {
        onChoice: [
          { option: "B", effect: { do: "run", text: null } },
          { option: "A", effect: { do: "skip" } },
        ],
      },
    ),
    link({ kind: "epic", repo: "dashpay/platform", number: 7005, release: false, nextStep: true }),
  ];

  const hostOptions = [
    option("A", "A container host with attached disks", "Hand the image to a host such as Fly.io; it runs it with a local disk.", "Set up the host, deploy from CI.", "small", ["HTTPS and certificates are handled."], ["A new vendor and a new bill."]),
    option("B", "A plain virtual server", "Rent a small server and run the container there.", "Write the deploy folder, then set the server up.", "medium", ["Cheapest, and fully under our control."], ["We patch and operate it ourselves."]),
    option("C", "A server in an existing AWS account", "A small EC2 instance with its own disk.", "Create the instance, the role and the bucket.", "medium", ["Billing sits with the team's other infrastructure."], ["More parts to set up for one container."]),
  ];
  let d14 = base(
    "D-14",
    "Which cloud host should the decisions service run on?",
    "It decides who can reach the register and who keeps it running. The phone and the team wait on it.",
    { state: "needsYou" },
    50,
    {
      project: "dashpay/pr-status-viewer",
      area: "service",
      options: hostOptions,
      authorPick: { option: "A", reason: "It leaves the least for anyone to operate." },
      grading: grading(
        40,
        [
          grade("A", [9, 8, 8, 8, 9, 9], ["Nothing to patch."], ["One machine with one disk."]),
          grade("B", [7, 7, 7, 5, 6, 8], ["A local disk by default."], ["Deploys need a login to the server."]),
          grade("C", [8, 8, 7, 5, 6, 8], ["The team already has the account."], ["Session Manager and roles to set up first."]),
        ],
        ["A", "It is always on, needs no patching, and gives SQLite the local disk it needs."],
        [],
        { proposedLevel: "critical" },
      ),
    },
  );
  d14 = withLinks(d14, [
    link({ kind: "epic", repo: "dashpay/platform", number: 7017, release: true, nextStep: false }),
    link({ kind: "questionCard", thread: "thr_host", card: "req-41" }),
    link({ kind: "decision", decision: "D-17" }),
  ]);

  const d15ReadAt: ReadAt[] = [{ kind: "commit", repo: "dashpay/platform", commit: SHA_A }];
  let d15 = base(
    "D-15",
    "Should an identity be capped at 64 keys in protocol version 16?",
    "Without a cap, reading a whole identity can grow to about 32 MB. Once version 16 ships, the cap is part of consensus.",
    { state: "needsYou" },
    30,
    {
      area: "drive",
      cannotBeUndone: true,
      dueAt: at(3 * 24),
      options: [
        option("A", "Cap at 64 keys", "No identity can hold more than 64 keys.", "A pull request adds the limit to SystemLimits.", "small", ["Bounds the read to about 64 KB."], ["An identity with more keys cannot add any."], { canBeUndone: false }),
        option("B", "Cap at 256 keys", "A looser limit of 256 keys.", "The same pull request with a larger number.", "small", ["Leaves room for heavy users."], ["Still a 256 KB read."], { canBeUndone: false }),
        option("C", "No cap", "Keep reading whole identities as they are.", "Nothing changes.", "none", ["Nothing to change."], ["The read stays unbounded."]),
      ],
      authorPick: { option: "A", reason: "No real identity has more than 20 keys." },
      readAt: d15ReadAt,
      grading: grading(
        8,
        [
          grade("A", [9, 9, 2, 8, 8, 9], ["Bounds the work a read can cost."], ["Cannot be undone once shipped."]),
          grade("B", [7, 8, 2, 8, 8, 8], ["Room for heavy users."], ["Four times the bound of A."]),
          grade("C", [3, 3, 10, 10, 2, 4], ["Nothing to ship."], ["Leaves the unbounded read in place."]),
        ],
        ["A", "64 is three times the largest identity on testnet and bounds the read."],
        d15ReadAt,
        {
          confidence: "medium",
          verified: [{ fact: "The largest identity on testnet holds 21 keys.", links: ["https://github.com/dashpay/platform/issues/6602"] }],
          wouldChangeMind: ["A wallet that rotates keys without removing old ones."],
          proposedLevel: "critical",
          proposedCannotBeUndone: true,
        },
        "xhigh",
      ),
    },
  );
  d15 = withLinks(d15, [link(pr(6034)), link(pr(6023)), link({ kind: "thread", thread: "thr_keys" })]);

  const d16ReadAt: ReadAt[] = [{ kind: "pullRequest", repo: "dashpay/platform", number: 6002, head: SHA_D }];
  let d16 = base(
    "D-16",
    "Should the token marketplace move from protocol version 16 to 17?",
    "The marketplace is not finished, and a feature that moves to a later version moves whole.",
    { state: "needsYou" },
    120,
    {
      area: "dpp",
      options: [
        option("A", "Ship it in 16", "Finish it in the next two weeks.", "Two more pull requests land before the cut.", "large", ["Users get it sooner."], ["Rushed work in consensus code."]),
        option("B", "Move it to 17", "Take it out of 16 and ship it whole in 17.", "A pull request moves the version gate.", "small", ["No rush."], ["Users wait one more release."]),
      ],
      authorPick: { option: "B", reason: "It is not finished." },
      readAt: d16ReadAt,
      grading: grading(
        100,
        [
          grade("A", [6, 4, 3, 3, 8, 5], ["Sooner for users."], ["Risky in consensus code."]),
          grade("B", [8, 9, 8, 8, 6, 9], ["Ships whole."], ["Later for users."]),
        ],
        ["B", "Moving it keeps consensus code from being rushed."],
        d16ReadAt,
      ),
    },
  );
  d16 = withLinks(d16, [link(pr(6002, SHA_C)), link({ kind: "issue", repo: "dashpay/platform", number: 5529 })]);

  let l3 = base(
    "L-3",
    "Should the unpaid internal error on deep rule lists be fixed in 5.1?",
    "It is not a halt, but it lets a transition cost nothing. Fixing it in 5.1 needs a new version of a shipped generation.",
    { state: "needsYou" },
    10,
    {
      visibility: "restricted",
      area: "drive-abci",
      options: [
        option("A", "Fix it in 5.2 only", "Leave 5.1 as it is.", "A pull request against v5.2-dev.", "small", ["5.1 stays set."], ["5.1 keeps the gap."]),
        option("B", "Fix it in 5.1 too", "Backport the fix.", "Two pull requests.", "medium", ["Closes the gap sooner."], ["5.1 is set in stone."]),
      ],
      authorPick: { option: "A", reason: "5.1 is set in stone, and it is not a halt." },
      grading: grading(
        6,
        [
          grade("A", [8, 7, 8, 8, 7, 9], ["Keeps 5.1 stable."], ["The gap stays in 5.1."]),
          grade("B", [6, 8, 5, 5, 6, 4], ["Closes the gap."], ["Breaks the rule that 5.1 is set."]),
        ],
        ["A", "It is not a halt, and 5.1 takes no backports."],
        [],
      ),
    },
  );
  l3 = withLinks(l3, [link({ kind: "thread", thread: "thr_sec_9" })]);

  let d22 = base(
    "D-22",
    "Should the Kotlin example app drop Android 8?",
    "Two of its libraries no longer support it, and the test runner fails on it.",
    { state: "needsYou" },
    72,
    {
      decider: "lklimek",
      filedBy: { login: "lklimek", thread: null },
      area: "kotlin-sdk",
      options: [
        option("A", "Drop Android 8", "Raise the minimum to Android 9.", "One pull request raises it.", "small", ["The libraries update."], ["A few old phones are left out."]),
        option("B", "Keep Android 8", "Pin the libraries.", "Nothing changes.", "none", ["Old phones keep working."], ["The libraries stay old."]),
      ],
      authorPick: { option: "A", reason: "Nobody tests on Android 8 any more." },
      grading: grading(60, [grade("A", [8, 9, 6, 8, 8, 8], ["Unblocks the update."], ["Leaves old phones out."]), grade("B", [5, 9, 9, 10, 3, 7], ["No change."], ["Stays blocked."])], ["A", "It unblocks the update."], []),
    },
  );
  d22 = withLinks(d22, [link(pr(5750), { addedBy: "lklimek" })]);

  const d23 = base(
    "D-23",
    "Should PR Status show CodeRabbit's nitpicks in the row?",
    "The row has room for two bubbles. A third would crowd the title.",
    { state: "needsYou" },
    200,
    {
      project: "dashpay/pr-status-viewer",
      area: "ui",
      // Filed as simple to grade: the standard model, at high.
      gradingDepth: "simple",
      options: [
        option("A", "Show them", "Add a third bubble for nitpicks.", "A small UI change.", "small", ["Everything at a glance."], ["Crowds the row."]),
        option("B", "Keep them in the detail", "Count them in the detail only.", "Nothing changes in the row.", "none", ["The row stays calm."], ["One more click."]),
      ],
      grading: {
        ...grading(180, [grade("A", [6, 10, 9, 8, 5, 7], ["At a glance."], ["Crowded."]), grade("B", [8, 10, 9, 10, 5, 8], ["Calm row."], ["Hidden."])], ["B", "The row is for what needs action; nitpicks rarely do."], []),
        model: MOCK_STANDARD_MODEL,
      },
    },
  );

  // --- Not graded (one with a grading asked for), and deferred ---------------

  const d17 = base(
    "D-17",
    "Should DashPay contact requests encrypt with ML-KEM-768 by default?",
    "Every wallet that sends a contact request follows this default.",
    { state: "needsYou" },
    4,
    {
      area: "dashpay",
      cannotBeUndone: true,
      options: [
        option("A", "Yes, by default", "New requests use ML-KEM-768.", "Wallets switch with the next release.", "medium", ["Safe against quantum attacks."], ["Larger requests."]),
        option("B", "Only when asked", "Keep the current default.", "Nothing changes.", "none", ["Smaller requests."], ["Not safe against quantum attacks."]),
      ],
      authorPick: { option: "A", reason: "The size is fine." },
    },
  );

  const d18 = base(
    "D-18",
    "Should the review bot's queue position show on the phone's cards?",
    "The card has little room, and the position changes every minute.",
    { state: "needsYou" },
    1,
    {
      project: "dashpay/pr-status-viewer",
      options: [
        option("A", "Show it", "Add the position to the review pill.", "A small UI change.", "small"),
        option("B", "Leave it in the detail", "Keep the card as it is.", "Nothing changes.", "none"),
      ],
    },
  );

  const d19 = base(
    "D-19",
    "Should P2PQKH addresses become the wallet's default?",
    "Every new address the wallet hands out would be post-quantum.",
    { state: "deferred", until: { kind: "event", name: "the 5.2 release" }, returnTo: "needsYou" },
    300,
    {
      area: "wallet",
      options: [
        option("A", "Make them the default", "New addresses are P2PQKH.", "The wallet switches after 5.2.", "medium", ["Post-quantum by default."], ["Larger transactions."]),
        option("B", "Keep them optional", "Users choose them.", "Nothing changes.", "none", ["Smaller transactions."], ["Few will choose them."]),
      ],
      grading: grading(280, [grade("A", [8, 8, 6, 6, 7, 8], ["Safe."], ["Larger."]), grade("B", [5, 7, 9, 10, 4, 7], ["Small."], ["Rarely chosen."])], ["A", "Defaults decide what most people use."], []),
    },
  );

  // --- Answered --------------------------------------------------------------

  const d20 = base(
    "D-20",
    "Should the decisions service keep a nightly encrypted copy in S3?",
    "Without a copy, losing the disk loses the register.",
    { state: "decided" },
    48,
    {
      project: "dashpay/pr-status-viewer",
      area: "deploy",
      options: [
        option("A", "Yes, nightly to S3", "Encrypt the database file and copy it to a bucket each night.", "A thread adds it to the deploy folder.", "small", ["Restorable."], ["One more bucket."]),
        option("B", "Snapshots only", "Rely on volume snapshots.", "Nothing to add.", "none", ["Nothing to build."], ["One safety, not two."]),
      ],
      authorPick: { option: "A", reason: "Two safeties are better than one." },
      grading: grading(40, [grade("A", [9, 9, 8, 7, 8, 9], ["Two safeties."], ["A bucket to keep."]), grade("B", [6, 8, 9, 10, 6, 7], ["Nothing to do."], ["One safety."])], ["A", "Two safeties."], []),
      outcome: { answer: { kind: "option", option: "A" }, note: "Use the instance's role, no keys in files.", decidedBy: MOCK_VIEWER, decidedAt: at(-1) },
      version: 6,
    },
  );

  const d21 = base(
    "D-21",
    "Should the SDK's nonce cache recover after a gap in the window?",
    "Without it, a wallet that slept for a day sends transitions that are refused.",
    { state: "decided" },
    96,
    {
      area: "sdk",
      options: [
        option("A", "Recover by itself", "Refetch the nonce when a gap is seen.", "Two threads start the work.", "medium", ["Wallets recover."], ["One more request."]),
        option("B", "Ask the user", "Show an error and a retry button.", "Nothing to build in the SDK.", "small", ["Simple."], ["Users see an error."]),
      ],
      authorPick: { option: "A", reason: "Users should never see this." },
      grading: grading(90, [grade("A", [9, 9, 8, 6, 8, 9], ["No error for users."], ["More code."]), grade("B", [5, 9, 9, 9, 6, 7], ["Simple."], ["Users see errors."])], ["A", "Recovering by itself is what users expect."], []),
      outcome: { answer: { kind: "option", option: "A" }, note: null, decidedBy: MOCK_VIEWER, decidedAt: at(-20) },
      version: 7,
    },
  );

  const d9 = base(
    "D-9",
    "Should every public SDK name stay until 6.0?",
    "Renames break callers, and 5.x promised a stable surface.",
    { state: "done" },
    24 * 30,
    {
      area: "sdk",
      options: [
        option("A", "Keep every name until 6.0", "No renames in 5.x.", "Renames wait for 6.0.", "none", ["Stable for callers."], ["Misleading names stay."]),
        option("B", "Allow renames with aliases", "Rename and keep the old name as an alias.", "Each rename adds an alias.", "small", ["Better names."], ["Two names for one thing."]),
      ],
      authorPick: { option: "A", reason: "We promised a stable surface." },
      outcome: { answer: { kind: "option", option: "A" }, note: "We promised a stable surface in the 5.0 notes.", decidedBy: MOCK_VIEWER, decidedAt: at(-24 * 20) },
    },
  );

  const d10 = base(
    "D-10",
    "Should the Rust SDK keep the blocking client behind a feature flag?",
    "The blocking client pulls in a second runtime.",
    { state: "carriedOut" },
    24 * 6,
    {
      decider: "lklimek",
      filedBy: { login: "lklimek", thread: null },
      area: "rs-sdk",
      options: [
        option("A", "Remove it", "Drop the blocking client.", "One pull request removes it.", "small"),
        option("B", "Keep it behind a flag", "Off by default.", "One pull request adds the flag.", "small"),
      ],
      outcome: { answer: { kind: "option", option: "B" }, note: "Two downstream tools still use it.", decidedBy: "lklimek", decidedAt: at(-24 * 3) },
    },
  );

  const d11 = base(
    "D-11",
    "Should Drive's fee schedule for document history stay at version 2?",
    "A new schedule changes what every history write costs.",
    { state: "done" },
    24 * 9,
    {
      decider: "shumkov",
      filedBy: { login: "shumkov", thread: null },
      area: "drive",
      options: [
        option("A", "Stay at version 2", "Keep the costs.", "Nothing changes.", "none"),
        option("B", "Move to version 3", "Charge per byte of history.", "A new schedule ships in 5.2.", "medium"),
      ],
      outcome: { answer: { kind: "option", option: "A" }, note: "The costs match what history writes do.", decidedBy: "shumkov", decidedAt: at(-24 * 6) },
    },
  );

  const l2 = base(
    "L-2",
    "Should the HASH160 key collision be fixed before 5.2?",
    "A key's hash registered first blocks the full key.",
    { state: "decided" },
    24 * 4,
    {
      visibility: "restricted",
      area: "drive",
      options: [
        option("A", "Fix before 5.2", "A pull request in 5.2.", "One pull request.", "small"),
        option("B", "Leave it", "It is not a halt.", "Nothing changes.", "none"),
      ],
      outcome: { answer: { kind: "option", option: "B" }, note: "Real state is fine.", decidedBy: MOCK_VIEWER, decidedAt: at(-24 * 2) },
    },
  );

  // --- Closed ----------------------------------------------------------------

  const closedOptions = [
    option("A", "Yes", "Do it.", "A small change.", "small"),
    option("B", "No", "Leave it.", "Nothing changes.", "none"),
  ];
  const d8 = base("D-8", "Should the app show sync errors as pop-up messages?", "They are easy to miss in the header.", { state: "withdrawn" }, 24 * 12, {
    project: "dashpay/pr-status-viewer",
    options: closedOptions,
  });
  const d7 = base("D-7", "Should the test helper be renamed?", "An agent asked; it is its own call.", { state: "notADecision" }, 24 * 11, {
    options: closedOptions,
  });
  const d6 = base("D-6", "Should the decisions service run on the Mac Studio?", "It decided who could reach the register.", { state: "replaced", by: "D-14" }, 24 * 10, {
    project: "dashpay/pr-status-viewer",
    options: closedOptions,
  });

  const decisions = [d12, d14, d15, d16, l3, d22, d23, d17, d18, d19, d20, d21, d9, d10, d11, l2, d8, d7, d6];

  // --- Actions ---------------------------------------------------------------

  const action = (id: string, decision: string, kind: Action["kind"], state: Action["state"], attempts = 0): Action => ({
    id,
    decision,
    kind,
    runBy: MOCK_VIEWER,
    state,
    attempts,
    createdAt: at(-1),
    updatedAt: at(-0.5),
  });
  const claim = { device: "mac-studio", computer: MOCK_COMPUTER, claimedAt: at(-0.1), expiresAt: at(0.1) };
  const actions: Action[] = [
    action("a_1", "D-20", { kind: "messageThread", thread: "thr_backup", text: "Decision D-20 has been answered." }, { state: "awaitingConfirmation" }),
    action(
      "a_2",
      "D-20",
      {
        kind: "startThread",
        link: "2",
        brief: {
          title: "Add the nightly encrypted copy",
          t3Project: "/Users/sam/src/pr-status-viewer",
          baseBranch: "master",
          provider: "claudeAgent_cliproxy",
          model: "claude-fable-5-2",
          effort: "high",
          prompt: "Add a nightly encrypted copy of the database to the deploy folder.",
        },
      },
      { state: "awaitingConfirmation" },
    ),
    action("a_3", "D-21", { kind: "messageThread", thread: "thr_nonce", text: "Decision D-21 has been answered." }, { state: "claimed", claim }, 1),
    action(
      "a_4",
      "D-21",
      {
        kind: "startThread",
        link: "2",
        brief: {
          title: "Recover the nonce cache after a gap",
          t3Project: "/Users/sam/src/platform",
          baseBranch: "v5.2-dev",
          provider: "claudeAgent_cliproxy",
          model: "claude-fable-5-2",
          effort: "high",
          prompt: "Refetch the nonce when the window has a gap.",
        },
      },
      { state: "done", result: { kind: "threadStarted", thread: "thr_nonce_fix" }, at: at(-10) },
      1,
    ),
    action(
      "a_5",
      "D-21",
      {
        kind: "startThread",
        link: "3",
        brief: {
          title: "Add a test for the nonce gap",
          t3Project: "/Users/sam/src/platform",
          baseBranch: "v5.2-dev",
          provider: "claudeAgent_cliproxy",
          model: "claude-fable-5-2",
          effort: "medium",
          prompt: "Add a test that sleeps through a window.",
        },
      },
      { state: "planned" },
    ),
    action(
      "a_6",
      "D-21",
      { kind: "comment", repo: "dashpay/platform", number: 5707, body: "Decision D-21 has been answered." },
      { state: "failed", error: "GitHub answered 502 Bad Gateway.", at: at(-2) },
      2,
    ),
  ];

  // --- History ---------------------------------------------------------------

  let eventNo = 0;
  const event = (decision: string, who: string, hoursAgo: number, kind: EventKind, summary: string, detail: unknown = null, thread: string | null = null): Event => ({
    id: `e${++eventNo}`,
    decision,
    who: { login: who, thread },
    at: at(-hoursAgo),
    kind,
    summary,
    detail,
  });
  const events: Event[] = [];
  for (const d of decisions) {
    const filedHours = (now - Date.parse(d.createdAt)) / HOUR;
    events.push(event(d.id, d.filedBy.login, filedHours, "filed", `Filed the decision for ${d.decider} to answer.`, null, d.filedBy.thread));
    if (d.grading) {
      events.push(
        event(
          d.id,
          d.filedBy.login,
          (now - Date.parse(d.grading.gradedAt)) / HOUR,
          "graded",
          `Graded by ${d.grading.model} at ${d.grading.effort} effort. It would choose option ${d.grading.report.pick.option}.`,
        ),
      );
    }
    if (d.outcome) {
      const opt = d.outcome.answer.kind === "option" ? d.options.find((o) => o.id === (d.outcome!.answer as { option: string }).option) : null;
      const answered = d.outcome.answer.kind === "option" ? `option ${d.outcome.answer.option}, "${opt?.title ?? ""}"` : d.outcome.answer.text;
      events.push(
        event(d.id, d.outcome.decidedBy, (now - Date.parse(d.outcome.decidedAt)) / HOUR, "decided", `Answered: ${answered}.`, { note: d.outcome.note }),
      );
    }
  }
  events.push(event("D-17", MOCK_VIEWER, 2, "gradingRequested", "Asked for a grading."));
  events.push(event("D-19", MOCK_VIEWER, 30, "deferred", "Deferred until the 5.2 release."));
  events.push(event("D-8", MOCK_VIEWER, 24 * 11, "withdrawn", "Withdrew the decision."));
  events.push(event("D-7", MOCK_VIEWER, 24 * 10, "notADecision", "Marked as not a decision."));
  events.push(event("D-6", MOCK_VIEWER, 24 * 2, "replaced", "Replaced by D-14."));
  const comment = "The rename also touches the JS SDK's wrapper, one line there too.";
  events.push(event("D-12", "lklimek", 3, "commented", comment, { text: comment }));
  const asked = "How many callers outside the SDK use the old name today?";
  events.push(event("D-12", MOCK_VIEWER, 2, "commented", asked, { text: asked, kind: "question" }));
  const replied = "Three: two in the wallet and one in the example app. None is in a released version.";
  events.push(event("D-12", MOCK_VIEWER, 1.5, "commented", replied, { text: replied, kind: "reply" }, "thr_grade_12"));
  events.push(event("D-21", MOCK_VIEWER, 19, "planConfirmed", "Confirmed the answer. 4 actions run."));
  events.push(event("D-21", MOCK_VIEWER, 10, "actionDone", "Done: start a new thread."));
  events.push(event("D-21", MOCK_VIEWER, 2, "actionFailed", "Could not post a comment: GitHub answered 502 Bad Gateway."));
  events.sort((a, b) => Date.parse(a.at) - Date.parse(b.at));

  // --- Inbox -----------------------------------------------------------------

  const proposal = (question: string, options: DecisionOption[], area: string): NewDecision => ({
    question,
    whyItMatters: "",
    decider: MOCK_VIEWER,
    project: "dashpay/platform",
    area,
    cannotBeUndone: false,
    gradingDepth: "full",
    options,
    authorPick: null,
    links: [],
    linkedDecisions: [],
    readAt: [],
    dueAt: null,
    visibility: "team",
  });
  const drafts: InboxDraft[] = [
    {
      id: "i3",
      filing: proposal(
        "Should the error codes be renumbered in protocol version 16?",
        [
          option("A", "Keep the old numbers", "Leave the codes as they are.", "Nothing changes.", "none"),
          option("B", "Renumber them", "Group the codes by band.", "The JS SDK's switch changes too.", "medium"),
        ],
        "dpp",
      ),
      sourceThread: "thr_err_codes",
      quote:
        "Before I merge this I need you to choose: keep the old error codes for version 15, or renumber them in version 16? Renumbering is cleaner but breaks the JS SDK's switch.",
      owner: MOCK_VIEWER,
      foundAt: at(-2),
      state: { state: "new" },
    },
    {
      id: "i2",
      filing: proposal(
        "Should the Swift wrapper wait for the FFI rename?",
        [
          option("A", "Add it now", "Write the wrapper against today's names.", "A pull request today.", "small"),
          option("B", "Wait for the rename", "Write it after the FFI rename lands.", "A pull request next week.", "small"),
        ],
        "swift-sdk",
      ),
      sourceThread: "thr_swift_wrap",
      quote: "I can either add the Swift wrapper now or wait for the FFI rename. Let me know which you prefer.",
      owner: MOCK_VIEWER,
      foundAt: at(-6),
      state: { state: "new" },
    },
    {
      id: "i1",
      filing: proposal(
        "Should a follow-up issue be opened for the Kotlin test flake?",
        [option("A", "Open the issue", "File it and link the failing runs.", "Someone picks it up later.", "small")],
        "kotlin-sdk",
      ),
      sourceThread: "thr_kotlin_flake",
      quote: "Do you want me to open the follow-up issue for the Kotlin flake, or leave it?",
      owner: MOCK_VIEWER,
      foundAt: at(-26),
      state: { state: "new" },
    },
    {
      id: "i0",
      filing: proposal(
        "Should the log line be shorter?",
        [option("A", "Yes", "Shorten it.", "A small change.", "small"), option("B", "No", "Leave it.", "Nothing.", "none")],
        "drive",
      ),
      sourceThread: "thr_log",
      quote: "Should I shorten that log line?",
      owner: MOCK_VIEWER,
      foundAt: at(-50),
      state: { state: "dismissed", reason: "Not a decision", at: at(-49) },
    },
  ];

  // --- Goals -----------------------------------------------------------------

  const goals: MockData["goals"] = {
    goals: [
      {
        id: "epic:dashpay/platform#7005",
        kind: "epic",
        title: "5.2 roadmap: SDK",
        url: "https://github.com/dashpay/platform/issues/7005",
        repo: "dashpay/platform",
        pullRequests: [
          { repo: "dashpay/platform", number: 6022, title: "fix(sdk, drive-abci): read document history on a network below protocol version 15", url: "https://github.com/dashpay/platform/pull/6022", state: "open" },
          { repo: "dashpay/platform", number: 6038, title: "feat(platform): prove the state before and after the block of a state transition", url: "https://github.com/dashpay/platform/pull/6038", state: "open" },
          { repo: "dashpay/platform", number: 6101, title: "refactor(sdk): rename the fetch call", url: "https://github.com/dashpay/platform/pull/6101", state: "open" },
        ],
        decisions: ["D-12", "D-16"],
        nextStep: "Decide D-12: it frees a pull request, a thread and the rename.",
        yours: true,
      },
      {
        id: "milestone:dashpay/platform:v5.1.0",
        kind: "milestone",
        title: "v5.1.0",
        url: "https://github.com/dashpay/platform/milestone/41",
        repo: "dashpay/platform",
        pullRequests: [
          { repo: "dashpay/platform", number: 6033, title: "fix(swift-sdk)!: list DPNS contests and query one contest's vote state in SwiftExampleApp", url: "https://github.com/dashpay/platform/pull/6033", state: "open" },
          { repo: "dashpay/platform", number: 6034, title: "Identity key cap", url: "https://github.com/dashpay/platform/pull/6034", state: "open" },
          { repo: "dashpay/platform", number: 5990, title: "fix(drive): bound the identity read", url: "https://github.com/dashpay/platform/pull/5990", state: "merged" },
        ],
        decisions: ["D-15"],
        nextStep: "Decide D-15: it is due in 3 days and cannot be undone.",
        yours: true,
      },
      {
        id: "epic:dashpay/platform#7016",
        kind: "epic",
        title: "Quorums on BLS24-509",
        url: "https://github.com/dashpay/platform/issues/7016",
        repo: "dashpay/platform",
        pullRequests: [
          { repo: "dashpay/platform", number: 7041, title: "docs: survey of quorums on BLS24-509", url: "https://github.com/dashpay/platform/pull/7041", state: "open" },
        ],
        decisions: [],
        nextStep: null,
        yours: false,
      },
    ],
  };

  const people: Person[] = [
    { login: MOCK_VIEWER, admin: true, addedBy: null, addedAt: at(-24 * 40) },
    { login: "lklimek", admin: false, addedBy: MOCK_VIEWER, addedAt: at(-24 * 30) },
    { login: "shumkov", admin: false, addedBy: MOCK_VIEWER, addedAt: at(-24 * 30) },
    { login: "octo-dev", admin: false, addedBy: MOCK_VIEWER, addedAt: at(-24 * 12) },
    // The made-up people the meetings mock names.
    { login: "ana", admin: false, addedBy: MOCK_VIEWER, addedAt: at(-24 * 10) },
    { login: "bruno", admin: false, addedBy: MOCK_VIEWER, addedAt: at(-24 * 10) },
    { login: "petra", admin: false, addedBy: MOCK_VIEWER, addedAt: at(-24 * 10) },
  ];

  const devices: Device[] = [
    { id: "mac-studio", name: MOCK_COMPUTER, owner: MOCK_VIEWER, kind: "person", createdAt: at(-24 * 40), lastSeenAt: at(-0.02), revokedAt: null },
    { id: "iphone", name: "Sam's iPhone", owner: MOCK_VIEWER, kind: "person", createdAt: at(-24 * 20), lastSeenAt: at(-48), revokedAt: null },
    { id: "old-mbp", name: "Old MacBook", owner: MOCK_VIEWER, kind: "person", createdAt: at(-24 * 90), lastSeenAt: at(-24 * 35), revokedAt: at(-24 * 30) },
    { id: "roadmap-tool", name: "Roadmap tool", owner: MOCK_VIEWER, kind: "feed", createdAt: at(-24 * 2), lastSeenAt: at(-3), revokedAt: null },
  ];

  return { decisions, actions, events, drafts, goals, people, devices };
}
