import { expect, type Page, test } from "@playwright/test";
import { openWithFakeBackend } from "./support/fake-backend";

const header = (page: Page) => page.locator("header");
const banner = (page: Page) => page.getByRole("region", { name: "Backend data source status" });
const button = (page: Page, name: string) => header(page).getByRole("button", { name, exact: true });

async function confirmPlan(page: Page) {
  await button(page, "Connect").click();
  await page.getByRole("dialog").getByRole("button", { name: "Confirm & Start" }).click();
}

test.describe("connection safety", () => {
  test("UT-1 the data source cannot be switched while a real session is up", async ({ page }) => {
    const backend = await openWithFakeBackend(page);
    await expect(button(page, "Disconnect")).toBeVisible();
    await expect(page.getByLabel("Backend data adapter")).toBeDisabled();

    await button(page, "Disconnect").click();
    await expect(button(page, "Connect")).toBeEnabled();
    expect(await backend.tunnel()).toBe("disconnected");
    await expect(page.getByLabel("Backend data adapter")).toBeEnabled();
  });

  test("UT-1 losing contact with the backend keeps the lock and Disconnect", async ({ page }) => {
    const backend = await openWithFakeBackend(page);
    await expect(button(page, "Disconnect")).toBeVisible();
    await backend.emit("multilink://lifecycle", {
      lifecycle: "unavailable",
      reason: "Service pipe closed",
      timestamp_utc: new Date().toISOString(),
    });
    await expect(banner(page)).toContainText("BACKEND UNAVAILABLE");
    await expect(page.getByLabel("Backend data adapter")).toBeDisabled();
    await button(page, "Disconnect").click();
    await expect.poll(() => backend.count("ml_disconnect")).toBe(1);
  });

  test("UT-1 a read-only backend does not offer Disconnect", async ({ page }) => {
    await openWithFakeBackend(page, { readOnly: true });
    await expect(button(page, "Disconnect")).toBeDisabled();
  });

  test("UT-2 Retry after a failed connect shows a new plan", async ({ page }) => {
    const backend = await openWithFakeBackend(page, { lifecycle: "disconnected", connectFails: true });
    await confirmPlan(page);
    await page.getByRole("alert").getByRole("button", { name: "Retry" }).click();
    await expect(page.getByRole("dialog")).toContainText("Confirm Multi-WAN Tunnel Connection");
    expect(await backend.count("ml_connect")).toBe(1);
    expect(await backend.count("ml_plan_connect")).toBe(2);
  });

  test("UT-2 connect returns the plan ID that was shown", async ({ page }) => {
    const backend = await openWithFakeBackend(page, { lifecycle: "disconnected" });
    await confirmPlan(page);
    await expect(button(page, "Disconnect")).toBeEnabled();
    expect(await backend.args("ml_connect")).toEqual([
      { request: { plan_id: "plan-1", confirmed: true } },
    ]);
  });

  test("UT-3 Cancel while connecting ends disconnected even if connect resolves later", async ({
    page,
  }) => {
    const backend = await openWithFakeBackend(page, {
      lifecycle: "disconnected",
      delays: { ml_connect: 1200 },
    });
    await confirmPlan(page);
    await page.getByRole("dialog").getByRole("button", { name: "Cancel" }).click();
    await expect(page.getByRole("dialog")).toBeHidden();
    // Connect must stay blocked until the abandoned attempt has settled.
    await expect(button(page, "Connect")).toHaveCount(0);
    await expect(button(page, "Connect")).toBeEnabled({ timeout: 5000 });
    expect(await backend.tunnel()).toBe("disconnected");
    await expect(header(page)).toContainText("Disconnected");
  });

  test("UT-4 a silent backend is marked stale and its rates are hidden", async ({ page }) => {
    await page.clock.install();
    const backend = await openWithFakeBackend(page);
    await expect(banner(page)).toContainText("LIVE FIELD:");
    await expect(page.getByTestId("combined-download-speed")).toHaveText("72.0");

    await page.clock.runFor(30_000);
    await expect(banner(page)).toContainText("LIVE FIELD (STALE)");
    await expect(header(page)).toContainText("Last known");
    await expect(page.getByText("Telemetry stale — showing last known connection state")).toBeVisible();
    await expect(page.getByTestId("combined-download-speed")).toHaveText("—");

    await backend.push("connected");
    await expect(banner(page)).toContainText("LIVE FIELD:");
    await expect(page.getByText("Telemetry stale — showing last known connection state")).toHaveCount(0);
    await expect(page.getByTestId("combined-download-speed")).toHaveText("72.0");
  });

  test("UT-4 an idle disconnected backend is not reported as stale", async ({ page }) => {
    await page.clock.install();
    await openWithFakeBackend(page, { lifecycle: "disconnected" });
    await expect(button(page, "Connect")).toBeEnabled();
    await page.clock.runFor(30_000);
    await expect(banner(page)).not.toContainText("STALE");
  });

  test("UT-6 an older snapshot cannot overwrite a newer pushed state", async ({ page }) => {
    const backend = await openWithFakeBackend(page, { delays: { ml_get_snapshot: 1000 } });
    await expect.poll(() => backend.count("ml_get_snapshot")).toBeGreaterThan(0);
    await backend.push("disconnected");
    await expect(button(page, "Connect")).toBeVisible();
    await page.waitForTimeout(1300);
    await expect(header(page)).toContainText("Disconnected");
  });

  test("UT-6 a lifecycle event before the first snapshot is not lost", async ({ page }) => {
    const backend = await openWithFakeBackend(page, { delays: { ml_get_snapshot: 1000 } });
    await expect.poll(() => backend.count("ml_get_snapshot")).toBeGreaterThan(0);
    await backend.emit("multilink://lifecycle", {
      lifecycle: "disconnected",
      reason: null,
      timestamp_utc: new Date().toISOString(),
      instance_id: "fake-1",
      sequence: 1000,
    });
    await page.waitForTimeout(1500);
    await expect(header(page)).toContainText("Disconnected");
  });

  test("UT-9 Connect works only from the disconnected state", async ({ page }) => {
    const backend = await openWithFakeBackend(page, { lifecycle: "disconnected" });
    await expect(button(page, "Connect")).toBeEnabled();
    for (const lifecycle of [
      "discovering",
      "handshaking",
      "connected",
      "degraded",
      "reconnecting",
      "disconnecting",
      "error",
    ] as const) {
      await backend.push(lifecycle);
      await expect(header(page).getByText("Disconnected", { exact: true })).toHaveCount(0);
      await expect(
        header(page).getByRole("button", { name: /^(Connect|Preparing\.\.\.)$/, disabled: false }),
        `Connect must not be available while ${lifecycle}`,
      ).toHaveCount(0);
    }
  });

  test("UT-9 a session error can be reset without starting a connection", async ({ page }) => {
    const backend = await openWithFakeBackend(page, { lifecycle: "error" });
    await button(page, "Reset Session").click();
    await expect(button(page, "Connect")).toBeEnabled();
    expect(await backend.count("ml_connect")).toBe(0);
  });
});
