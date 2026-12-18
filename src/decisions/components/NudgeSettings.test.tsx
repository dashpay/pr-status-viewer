// The "Slack nudges" section of Decisions settings, on the mock backend.
import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { DecisionsError } from "../api";
import { NUDGES_NOT_DELIVERED } from "../lib/nudgeText";
import { MOCK_VIEWER } from "../mock/data";
import { createMockDecisionsApi } from "../mock/mockApi";
import { newNudgeSettings } from "../mock/nudges";
import { renderDecisions } from "../testUtils";
import { SettingsDialog } from "./SettingsDialog";

const section = (name: string) => screen.getByRole("region", { name });

describe("Slack nudges in Decisions settings", () => {
  it("should show the viewer's own nudges and change them at the version read", async () => {
    const user = userEvent.setup();
    const { api } = await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const nudges = section("Slack nudges");
    const toggle = await within(nudges).findByRole("switch", { name: /Send me Slack nudges/ });
    expect(toggle).toBeChecked();
    expect(toggle).toHaveAccessibleDescription(/when an expectation or a question lands on you/);
    expect(within(nudges).getByRole("textbox", { name: "Slack member ID" })).toHaveValue("U012AB3CD");
    expect(within(nudges).getByRole("combobox", { name: "Time zone" })).toHaveValue("Europe/Berlin");
    // The last few sent, each with its state in words.
    const recent = within(nudges).getAllByRole("listitem");
    expect(recent.map((item) => item.textContent)).toEqual([
      expect.stringMatching(/^Waits on you Q-2.*Sent$/),
      expect.stringMatching(/^Due soon E-3.*Sent$/),
      expect.stringMatching(/^Waits on you E-1.*May have been sent$/),
      expect.stringMatching(/^Welcome Nudges turned on.*Sent$/),
    ]);
    expect(within(nudges).queryByText(NUDGES_NOT_DELIVERED)).toBeNull();

    const save = within(nudges).getByRole("button", { name: "Save" });
    expect(save).toBeDisabled();
    const quiet = within(nudges).getByRole("group", { name: "Quiet hours" });
    await user.selectOptions(within(quiet).getByRole("combobox", { name: "From" }), "20");
    expect(quiet).toHaveAccessibleDescription("Nothing is sent from 20:00 to 09:00. What falls due then waits until they are over.");
    await user.click(within(nudges).getByRole("checkbox", { name: "Quiet at weekends" }));
    await user.click(save);
    expect(await within(nudges).findByText("Saved.")).toBeInTheDocument();
    const stored = await api.nudgeSettings();
    expect(stored.settings.quiet).toEqual({ from: 20, to: 9, weekends: false });
    expect(stored.settings.version).toBe(2);
    expect(save).toBeDisabled();
  });

  it("should refuse a member ID that is not one before anything is sent", async () => {
    const user = userEvent.setup();
    const { api } = await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const put = vi.spyOn(api, "putNudgeSettings");
    const nudges = section("Slack nudges");
    const member = await within(nudges).findByRole("textbox", { name: "Slack member ID" });
    await user.clear(member);
    await user.type(member, "@sam");
    expect(member).toHaveAccessibleDescription(/^That is not a Slack member ID\./);
    expect(member).toBeInvalid();
    const save = within(nudges).getByRole("button", { name: "Save" });
    expect(save).toBeDisabled();
    // On with no member ID at all cannot be saved either.
    await user.clear(member);
    expect(member).toHaveAccessibleDescription("Give your Slack member ID to get nudges in Slack.");
    expect(save).toBeDisabled();
    // Off, the account can be unlinked.
    await user.click(within(nudges).getByRole("switch", { name: /Send me Slack nudges/ }));
    expect(within(nudges).getByText("Off")).toBeInTheDocument();
    await user.click(save);
    await waitFor(() => expect(put).toHaveBeenCalledTimes(1));
    expect(put.mock.calls[0][0]).toMatchObject({ expectedVersion: 1, slackUser: null, on: false });
  });

  it("should start someone who never set any in this computer's time zone, and say when the service sends nothing", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    vi.spyOn(api, "nudgeSettings").mockResolvedValue({ settings: newNudgeSettings(MOCK_VIEWER), delivery: false, recent: [] });
    await renderDecisions(<SettingsDialog onClose={() => undefined} />, { api });
    const nudges = section("Slack nudges");
    expect(await within(nudges).findByText(NUDGES_NOT_DELIVERED)).toBeInTheDocument();
    expect(within(nudges).getByRole("switch", { name: /Send me Slack nudges/ })).not.toBeChecked();
    expect(within(nudges).getByRole("textbox", { name: "Slack member ID" })).toHaveValue("");
    const here = Intl.DateTimeFormat().resolvedOptions().timeZone;
    expect(within(nudges).getByRole("combobox", { name: "Time zone" })).toHaveValue(here);
    expect(within(nudges).queryByRole("list")).toBeNull();
  });

  it("should show the settings as they are now when they were changed elsewhere", async () => {
    const user = userEvent.setup();
    const { api } = await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    vi.spyOn(api, "putNudgeSettings").mockRejectedValueOnce(
      new DecisionsError({ code: "version_conflict", message: "The settings have changed since they were read.", currentVersion: 2 }),
    );
    const read = vi.spyOn(api, "nudgeSettings");
    const nudges = section("Slack nudges");
    await user.click(await within(nudges).findByRole("checkbox", { name: "Quiet at weekends" }));
    await user.click(within(nudges).getByRole("button", { name: "Save" }));
    expect(await within(nudges).findByRole("alert")).toHaveTextContent("Your nudge settings were changed elsewhere.");
    expect(read).toHaveBeenCalled();
    expect(within(nudges).getByRole("checkbox", { name: "Quiet at weekends" })).toBeChecked();
  });

  it("should say why Slack could not reach the viewer", async () => {
    const api = createMockDecisionsApi({ latencyMs: 0 });
    const settings = { ...newNudgeSettings(MOCK_VIEWER), slackUser: "U0NOPE", on: true, version: 1, problem: "Slack could not deliver a nudge to U0NOPE (user_not_found)." };
    vi.spyOn(api, "nudgeSettings").mockResolvedValue({ settings, delivery: true, recent: [] });
    await renderDecisions(<SettingsDialog onClose={() => undefined} />, { api });
    const nudges = section("Slack nudges");
    expect(await within(nudges).findByRole("status")).toHaveTextContent("Not delivered. Slack could not deliver a nudge to U0NOPE (user_not_found).");
  });

  it("should not show nudges while the team's service is not connected", async () => {
    await renderDecisions(<SettingsDialog onClose={() => undefined} />, { mock: { state: "signedOut" } });
    expect(screen.queryByRole("region", { name: "Slack nudges" })).toBeNull();
  });
});
