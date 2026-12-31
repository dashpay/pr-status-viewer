import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { MOCK_BAD_TOKEN, createMockDecisionsApi } from "../mock/mockApi";
import { PHONE, renderDecisions } from "../testUtils";
import { DRAFT_MEETINGS_EXPLAINED, GROUP_ROADMAP_EXPLAINED, RUN_QA_EXPLAINED, SettingsDialog } from "./SettingsDialog";
import { GOOGLE_EXPLAINED } from "./GoogleMeetSettings";
import { MOCK_GOOGLE_EMAIL } from "../mock/meetings";

const section = (name: string) => screen.getByRole("region", { name });

describe("Decisions settings", () => {
  it("should say how reaching the team's service goes", async () => {
    await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const service = section("The team's decisions service");
    expect(service).toHaveTextContent("Connected as QuantumExplorer");
    expect(service).toHaveTextContent("https://decisions.example.org");
    expect(within(service).getByRole("button", { name: "Sign out of the service" })).toBeInTheDocument();
  });

  it("should offer the runner switch off by default, explain it, and keep its limits off with it", async () => {
    const user = userEvent.setup();
    const { decisions } = await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const runner = section("This computer");
    const toggle = await within(runner).findByRole("switch", { name: /This computer carries out decisions/ });
    await waitFor(() => expect(toggle).toBeEnabled());
    expect(toggle).not.toBeChecked();
    expect(within(runner).getByText("Off")).toBeInTheDocument();
    expect(toggle).toHaveAccessibleDescription(
      /message the threads that wait, start prepared threads, answer question cards, and start gradings/,
    );
    expect(within(runner).getByRole("spinbutton", { name: "New threads a day, at most" })).toBeDisabled();
    await user.click(toggle);
    await waitFor(() => expect(decisions.getState().runner?.enabled).toBe(true));
    expect(within(runner).getByText("On")).toBeInTheDocument();
    const cap = within(runner).getByRole("spinbutton", { name: "New threads a day, at most" });
    expect(cap).toBeEnabled();
    await user.clear(cap);
    await user.type(cap, "3{Enter}");
    await waitFor(() => expect(decisions.getState().runner?.maxStartsPerDay).toBe(3));
    await user.click(within(runner).getByRole("checkbox", { name: "Run the gradings asked for on this computer" }));
    await waitFor(() => expect(decisions.getState().runner?.gradeNewDecisions).toBe(false));
  });

  it("should offer grouping the roadmap off by default, say what it costs, and keep it off while the runner is off", async () => {
    const user = userEvent.setup();
    const { decisions, api } = await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const runner = section("This computer");
    const grouping = await within(runner).findByRole("checkbox", { name: "Group the roadmap on this computer" });
    expect(grouping).not.toBeChecked();
    // It does nothing unless this computer carries out decisions, so it cannot be set until that is on.
    expect(grouping).toBeDisabled();
    expect(grouping).toHaveAccessibleDescription(GROUP_ROADMAP_EXPLAINED);
    expect(GROUP_ROADMAP_EXPLAINED).toMatch(/at most one agent thread every 20 hours for the whole team/);
    expect(GROUP_ROADMAP_EXPLAINED).toMatch(/each run costs money/);
    const toggle = within(runner).getByRole("switch", { name: /This computer carries out decisions/ });
    await waitFor(() => expect(toggle).toBeEnabled());
    await user.click(toggle);
    await waitFor(() => expect(decisions.getState().runner?.enabled).toBe(true));
    // Turning the runner on does not turn the grouping on with it.
    expect(decisions.getState().runner?.groupRoadmap).toBe(false);
    expect(grouping).toBeEnabled();
    await user.click(grouping);
    await waitFor(() => expect(decisions.getState().runner?.groupRoadmap).toBe(true));
    expect(grouping).toBeChecked();
    expect(await api.runnerSettings()).toEqual({ enabled: true, maxStartsPerDay: 5, gradeNewDecisions: true, groupRoadmap: true, draftMeetings: false, answerWhatsLeft: false, runQa: false });
    // The other settings are left as they were.
    await user.click(grouping);
    await waitFor(() => expect(decisions.getState().runner?.groupRoadmap).toBe(false));
    expect(await api.runnerSettings()).toEqual({ enabled: true, maxStartsPerDay: 5, gradeNewDecisions: true, groupRoadmap: false, draftMeetings: false, answerWhatsLeft: false, runQa: false });
  });

  it("should offer running QA off by default, say what it costs, and save it", async () => {
    const user = userEvent.setup();
    const { decisions, api } = await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const runner = section("This computer");
    const qa = await within(runner).findByRole("checkbox", { name: "Run QA on this computer" });
    expect(qa).not.toBeChecked();
    expect(qa).toBeDisabled();
    expect(qa).toHaveAccessibleDescription(RUN_QA_EXPLAINED);
    for (const words of [/local network/, /Opus 5\.6/, /one run at a time/, /150 GB free/, /can take hours, costs model time/, /counts against the cap above/]) {
      expect(RUN_QA_EXPLAINED).toMatch(words);
    }
    const toggle = within(runner).getByRole("switch", { name: /This computer carries out decisions/ });
    await waitFor(() => expect(toggle).toBeEnabled());
    await user.click(toggle);
    await waitFor(() => expect(decisions.getState().runner?.enabled).toBe(true));
    expect(decisions.getState().runner?.runQa).toBe(false);
    await user.click(qa);
    await waitFor(() => expect(decisions.getState().runner?.runQa).toBe(true));
    expect((await api.runnerSettings()).runQa).toBe(true);
  });

  it("should not offer the runner on a phone", async () => {
    await renderDecisions(<SettingsDialog onClose={() => undefined} />, { appInfo: PHONE });
    await screen.findByRole("switch", { name: /Send me Slack nudges/ });
    expect(screen.queryByRole("switch", { name: /This computer carries out decisions/ })).toBeNull();
    expect(screen.queryByRole("region", { name: "Google Meet" })).toBeNull();
    expect(screen.queryByRole("checkbox", { name: "Draft from meetings on this computer" })).toBeNull();
  });

  it("should offer drafting from meetings off by default, say what it does, and keep it off while the runner is off", async () => {
    const user = userEvent.setup();
    const { decisions, api } = await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const runner = section("This computer");
    const drafting = await within(runner).findByRole("checkbox", { name: "Draft from meetings on this computer" });
    await waitFor(() => expect(decisions.getState().runner).not.toBeNull());
    expect(drafting).not.toBeChecked();
    expect(drafting).toBeDisabled();
    expect(drafting).toHaveAccessibleDescription(DRAFT_MEETINGS_EXPLAINED);
    await user.click(within(runner).getByRole("switch", { name: /This computer carries out decisions/ }));
    await waitFor(() => expect(drafting).toBeEnabled());
    // Turning the runner on does not turn drafting on with it.
    expect(decisions.getState().runner?.draftMeetings).toBe(false);
    await user.click(drafting);
    await waitFor(() => expect(decisions.getState().runner?.draftMeetings).toBe(true));
    expect(await api.runnerSettings()).toMatchObject({ enabled: true, draftMeetings: true, answerWhatsLeft: false, runQa: false });
  });

  it("should sign in to Google Meet, say what can be read, and sign out again", async () => {
    const user = userEvent.setup();
    const { decisions } = await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const google = await screen.findByRole("region", { name: "Google Meet" });
    await within(google).findByText("Signed out");
    expect(google).toHaveTextContent(GOOGLE_EXPLAINED);
    expect(GOOGLE_EXPLAINED).toMatch(/only the meetings you organize/);
    // Drafting from meetings is off, so nothing is read now, and it says so.
    expect(google).toHaveTextContent("“Draft from meetings on this computer” is off, so nothing is read now.");
    await user.click(within(google).getByRole("button", { name: "Sign in with Google" }));
    await within(google).findByText("Signed in");
    expect(google).toHaveTextContent(`Signed in as ${MOCK_GOOGLE_EMAIL}`);
    expect(google).toHaveTextContent("Gemini notes: can be read");
    const organized = within(google).getByRole("switch", { name: /Read every meeting I organize/ });
    expect(organized).not.toBeChecked();
    await user.click(organized);
    await waitFor(() => expect(decisions.getState().google?.reading.organized).toBe(true));
    await user.click(within(google).getByRole("button", { name: "Sign out of Google" }));
    await within(google).findByText("Signed out");
    expect(within(google).getByRole("button", { name: "Sign in with Google" })).toBeInTheDocument();
  });

  it("should say when Gemini notes cannot be read", async () => {
    const user = userEvent.setup();
    const { api } = await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const google = await screen.findByRole("region", { name: "Google Meet" });
    const signedIn = await api.googleSignIn();
    vi.spyOn(api, "googleSignIn").mockResolvedValue({ ...signedIn, notes: false });
    await user.click(await within(google).findByRole("button", { name: "Sign in with Google" }));
    await waitFor(() => expect(google).toHaveTextContent("Gemini notes: not allowed; only transcripts are read"));
  });

  it("should add a meeting series by its Meet link, keep its code, and remove it", async () => {
    const user = userEvent.setup();
    const { api, decisions } = await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const google = await screen.findByRole("region", { name: "Google Meet" });
    await user.click(await within(google).findByRole("button", { name: "Sign in with Google" }));
    const add = await within(google).findByRole("textbox", { name: "Add a meeting series: a Meet link or code" });
    expect(google).toHaveTextContent("None chosen.");
    await user.type(add, "https://example.org/abc");
    await user.click(within(google).getByRole("button", { name: "Add" }));
    expect(within(google).getByText("Paste a Google Meet link, or a meeting code such as abc-mnop-xyz.")).toBeInTheDocument();
    const save = vi.spyOn(api, "setGoogleReading");
    await user.clear(add);
    await user.type(add, "https://meet.google.com/abc-mnop-xyz?authuser=0");
    await user.click(within(google).getByRole("button", { name: "Add" }));
    await waitFor(() => expect(decisions.getState().google?.reading.series).toEqual(["abc-mnop-xyz"]));
    expect(save).toHaveBeenCalledWith({ organized: false, series: ["abc-mnop-xyz"] });
    expect(within(google).getByText("abc-mnop-xyz")).toBeInTheDocument();
    expect(add).toHaveValue("");
    await user.click(within(google).getByRole("button", { name: "Remove abc-mnop-xyz" }));
    await waitFor(() => expect(decisions.getState().google?.reading.series).toEqual([]));
    expect(within(google).queryByText("abc-mnop-xyz")).toBeNull();
  });

  it("should say only that Google Meet is not set up where the team's service hands out no Google client", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    vi.spyOn(api, "google").mockResolvedValue({
      state: "notAvailable",
      email: null,
      notes: false,
      reading: { organized: false, series: [] },
      lastReadAt: null,
      message: "Google Meet is not set up for the team yet.",
      signInKept: false,
    });
    await renderDecisions(<SettingsDialog onClose={() => undefined} />, { api });
    const google = await screen.findByRole("region", { name: "Google Meet" });
    await within(google).findByText("Google Meet is not set up for the team yet.");
    expect(within(google).queryByRole("button")).toBeNull();
    expect(within(google).queryByRole("switch")).toBeNull();
    expect(google).not.toHaveTextContent(GOOGLE_EXPLAINED);
  });

  it("should still offer to sign out of Google where a sign-in is kept and there is no Google client", async () => {
    const user = userEvent.setup();
    const api = createMockDecisionsApi({ latencyMs: 0 });
    const noClient = {
      state: "notAvailable" as const,
      email: null,
      notes: false,
      reading: { organized: false, series: [] },
      lastReadAt: null,
      message: "Google Meet is not set up for the team yet.",
    };
    vi.spyOn(api, "google").mockResolvedValue({ ...noClient, signInKept: true });
    const signOut = vi.spyOn(api, "googleSignOut").mockResolvedValue({ ...noClient, signInKept: false });
    await renderDecisions(<SettingsDialog onClose={() => undefined} />, { api });
    const google = await screen.findByRole("region", { name: "Google Meet" });
    await within(google).findByText("A Google sign-in is still kept on this computer. Nothing is read with it now.");
    expect(within(google).queryByRole("button", { name: "Sign in with Google" })).toBeNull();
    await user.click(within(google).getByRole("button", { name: "Sign out of Google" }));
    await waitFor(() => expect(signOut).toHaveBeenCalledTimes(1));
    await waitFor(() => expect(within(google).queryByRole("button")).toBeNull());
    expect(google).toHaveTextContent("Google Meet is not set up for the team yet.");
  });

  it("should sign in with a device token pasted once, and forget it at once", async () => {
    const user = userEvent.setup();
    const { decisions } = await renderDecisions(<SettingsDialog onClose={() => undefined} />, { mock: { state: "signedOut" } });
    const service = section("The team's decisions service");
    expect(service).toHaveTextContent("Signed out");
    const token = within(service).getByLabelText("Device token");
    expect(token).toHaveAttribute("type", "password");
    await user.type(token, MOCK_BAD_TOKEN);
    await user.click(within(service).getByRole("button", { name: "Sign in" }));
    expect(await within(service).findByRole("alert")).toHaveTextContent("The service did not accept that token.");
    expect(token).toHaveValue("");
    await user.type(token, "dt_live_GOOD");
    await user.click(within(service).getByRole("button", { name: "Sign in" }));
    await waitFor(() => expect(decisions.getState().connection?.state).toBe("connected"));
    expect(service).toHaveTextContent("Connected as QuantumExplorer");
  });

  it("should list the people who may sign in, for an admin, and add one", async () => {
    const user = userEvent.setup();
    await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const people = section("People who may sign in");
    await within(people).findByText("lklimek");
    expect(within(people).queryByRole("button", { name: "Remove QuantumExplorer" })).toBeNull();
    await user.type(within(people).getByRole("textbox", { name: "Add a GitHub login" }), "@ana-dev");
    await user.click(within(people).getByRole("button", { name: "Add" }));
    expect(await within(people).findByText("ana-dev")).toBeInTheDocument();
    await user.click(within(people).getByRole("button", { name: "Remove lklimek" }));
    await waitFor(() => expect(within(people).queryByText("lklimek")).toBeNull());
  });

  it("should let an admin say who is a DCG team member, and nobody is one until then", async () => {
    const user = userEvent.setup();
    const { api } = await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const people = section("People who may sign in");
    const box = await within(people).findByRole("checkbox", { name: "lklimek is a DCG team member" });
    expect(box).not.toBeChecked();
    expect(people).toHaveTextContent("A DCG team member reads every restricted decision (S-).");
    await user.click(box);
    await waitFor(() => expect(box).toBeChecked());
    expect((await api.people()).find((p) => p.login === "lklimek")?.dcg).toBe(true);
    await user.click(box);
    await waitFor(() => expect(box).not.toBeChecked());
  });

  it("should let an admin say who may agree to an override and who the CTO is", async () => {
    const user = userEvent.setup();
    const { api } = await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const people = section("People who may sign in");
    const overrides = await within(people).findByRole("checkbox", { name: "lklimek may agree to an override" });
    const cto = within(people).getByRole("checkbox", { name: "lklimek is the CTO" });
    expect(overrides).not.toBeChecked();
    await user.click(overrides);
    await waitFor(() => expect(overrides).toBeChecked());
    await user.click(cto);
    await waitFor(() => expect(cto).toBeChecked());
    // Saying one thing leaves the others as they were.
    expect((await api.people()).find((p) => p.login === "lklimek")).toMatchObject({ overrides: true, cto: true });
    expect(within(people).getByRole("checkbox", { name: "lklimek is a DCG team member" })).not.toBeChecked();
  });

  it("should list the teams with their lead and members, and let an admin add, edit and remove one", async () => {
    const user = userEvent.setup();
    const { api } = await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const teams = section("Teams");
    const mobile = (await within(teams).findByText("Mobile")).closest("li")!;
    expect(mobile).toHaveTextContent("mobile");
    expect(mobile).toHaveTextContent("Lead lklimek · Members shumkov, octo-dev");
    expect(within(teams).getByText("Platform SDK").closest("li")).toHaveTextContent("Lead shumkov · No other members");

    // Add one. What the service refuses is said beside the field it names.
    await user.click(within(teams).getByRole("button", { name: "Add a team" }));
    const form = within(teams).getByRole("form", { name: "New team" });
    await user.type(within(form).getByRole("textbox", { name: "Short name" }), "core");
    await user.type(within(form).getByRole("textbox", { name: "Lead" }), "nobody-here");
    await user.type(within(form).getByRole("textbox", { name: "Members" }), "@lklimek, shumkov");
    await user.click(within(form).getByRole("button", { name: "Add the team" }));
    await waitFor(() => expect(within(form).getByRole("textbox", { name: "Title" })).toHaveAccessibleDescription("The team's title is empty."));
    expect(within(form).getByRole("textbox", { name: "Lead" })).toHaveAccessibleDescription(
      "nobody-here is not on the list of people who may sign in, so could never answer.",
    );
    await user.type(within(form).getByRole("textbox", { name: "Title" }), "Core");
    await user.clear(within(form).getByRole("textbox", { name: "Lead" }));
    await user.type(within(form).getByRole("textbox", { name: "Lead" }), "octo-dev");
    await user.click(within(form).getByRole("button", { name: "Add the team" }));
    const core = (await within(teams).findByText("Core")).closest("li")!;
    expect(core).toHaveTextContent("Lead octo-dev · Members lklimek, shumkov");
    expect(await api.teams()).toContainEqual({ name: "core", title: "Core", lead: "octo-dev", members: ["lklimek", "shumkov"] });
    expect(within(teams).queryByRole("form")).toBeNull();

    // Edit it: the short name never changes.
    await user.click(within(teams).getByRole("button", { name: "Edit Core" }));
    const edit = within(teams).getByRole("form", { name: "Edit core" });
    expect(within(edit).getByRole("textbox", { name: "Short name" })).toBeDisabled();
    expect(within(edit).getByRole("textbox", { name: "Members" })).toHaveValue("lklimek, shumkov");
    await user.clear(within(edit).getByRole("textbox", { name: "Members" }));
    await user.click(within(edit).getByRole("button", { name: "Save the team" }));
    await waitFor(() => expect(within(teams).getByText("Core").closest("li")).toHaveTextContent("Lead octo-dev · No other members"));

    await user.click(within(teams).getByRole("button", { name: "Remove Core" }));
    await waitFor(() => expect(within(teams).queryByText("Core")).toBeNull());
    expect((await api.teams()).map((t) => t.name)).toEqual(["mobile", "platform-sdk"]);
  });

  it("should refuse a short name that is not one before anything is sent", async () => {
    const user = userEvent.setup();
    const { api } = await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const put = vi.spyOn(api, "putTeam");
    const teams = section("Teams");
    await user.click(await within(teams).findByRole("button", { name: "Add a team" }));
    const form = within(teams).getByRole("form", { name: "New team" });
    await user.type(within(form).getByRole("textbox", { name: "Short name" }), "Core Team");
    await user.type(within(form).getByRole("textbox", { name: "Lead" }), "lklimek");
    await user.click(within(form).getByRole("button", { name: "Add the team" }));
    expect(within(form).getByRole("textbox", { name: "Short name" })).toHaveAccessibleDescription(
      "Use 1 to 39 lower-case letters, digits or hyphens, such as mobile.",
    );
    expect(put).not.toHaveBeenCalled();
  });

  it("should show the teams to someone who is not an admin, without the ways to change them", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    const who = api.whoAmI.bind(api);
    api.whoAmI = async () => ({ ...(await who()), admin: false });
    await renderDecisions(<SettingsDialog onClose={() => undefined} />, { api });
    const teams = section("Teams");
    expect(await within(teams).findByText("Mobile")).toBeInTheDocument();
    expect(within(teams).queryByRole("button", { name: "Add a team" })).toBeNull();
    expect(within(teams).queryByRole("button", { name: /^Edit / })).toBeNull();
    expect(within(teams).queryByRole("button", { name: /^Remove / })).toBeNull();
    // People stay the admin's.
    expect(screen.queryByRole("region", { name: "People who may sign in" })).toBeNull();
  });

  it("should not show teams while the team's service is not connected", async () => {
    await renderDecisions(<SettingsDialog onClose={() => undefined} />, { mock: { state: "signedOut" } });
    expect(screen.queryByRole("region", { name: "Teams" })).toBeNull();
  });

  it("should show a new device's token once", async () => {
    const user = userEvent.setup();
    await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const devices = section("Your devices");
    await within(devices).findByText("Sam's iPhone");
    expect(within(devices).getByText("Revoked")).toBeInTheDocument();
    expect(within(devices).getByText(/\(this one\)/)).toBeInTheDocument();
    // A tool's token says what it is.
    expect(within(devices).getByText("Roadmap tool")).toBeInTheDocument();
    expect(within(devices).getByText("(feed token, reads the feed only)")).toBeInTheDocument();
    await user.type(within(devices).getByRole("textbox", { name: "Add a device" }), "Work laptop");
    await user.click(within(devices).getByRole("button", { name: "Make a token" }));
    const token = await within(devices).findByRole("textbox", { name: "Token for Work laptop" });
    expect((token as HTMLInputElement).value).toMatch(/^dt_live_/);
    expect(within(devices).getByText(/This is the only time it is shown/)).toBeInTheDocument();
    await user.click(within(devices).getByRole("button", { name: "I have saved it" }));
    expect(within(devices).queryByRole("textbox", { name: "Token for Work laptop" })).toBeNull();
  });
});
