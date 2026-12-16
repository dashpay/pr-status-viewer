import { screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { MOCK_BAD_TOKEN } from "../mock/mockApi";
import { PHONE, renderDecisions } from "../testUtils";
import { SettingsDialog } from "./SettingsDialog";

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
    await user.click(within(runner).getByRole("checkbox", { name: "Grade new decisions on this computer" }));
    await waitFor(() => expect(decisions.getState().runner?.gradeNewDecisions).toBe(false));
  });

  it("should not offer the runner on a phone", async () => {
    await renderDecisions(<SettingsDialog onClose={() => undefined} />, { appInfo: PHONE });
    expect(screen.queryByRole("switch")).toBeNull();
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

  it("should show a new device's token once", async () => {
    const user = userEvent.setup();
    await renderDecisions(<SettingsDialog onClose={() => undefined} />);
    const devices = section("Your devices");
    await within(devices).findByText("Sam's iPhone");
    expect(within(devices).getByText("Revoked")).toBeInTheDocument();
    expect(within(devices).getByText(/\(this one\)/)).toBeInTheDocument();
    await user.type(within(devices).getByRole("textbox", { name: "Add a device" }), "Work laptop");
    await user.click(within(devices).getByRole("button", { name: "Make a token" }));
    const token = await within(devices).findByRole("textbox", { name: "Token for Work laptop" });
    expect((token as HTMLInputElement).value).toMatch(/^dt_live_/);
    expect(within(devices).getByText(/This is the only time it is shown/)).toBeInTheDocument();
    await user.click(within(devices).getByRole("button", { name: "I have saved it" }));
    expect(within(devices).queryByRole("textbox", { name: "Token for Work laptop" })).toBeNull();
  });
});
