import { expect, type Page, test } from "@playwright/test";
import { openWithFakeBackend } from "./support/fake-backend";

const nav = (page: Page, name: string) =>
  page.getByRole("navigation").getByRole("button", { name: new RegExp(`^${name}`) }).click();
const capField = (page: Page) => page.getByLabel("Data cap GB for WiFi Local");
const reorder = (page: Page) => page.getByLabel("Reorder Timeout (0–64 ms)");
const save = (page: Page) => page.getByRole("button", { name: "Save Changes" });

test.describe("backend data", () => {
  for (const field of ["events", "paths", "freshness", "connection.lifecycle", "analytics"]) {
    test(`UT-5 a snapshot without ${field} shows an error instead of a blank app`, async ({ page }) => {
      await openWithFakeBackend(page, { dropField: field });
      await expect(page.getByRole("region", { name: "Backend data source status" })).toContainText(
        "BACKEND UNAVAILABLE",
      );
      await expect(page.locator("main")).toContainText(field);
    });
  }

  test("UT-5 a malformed connect reply still leaves Disconnect available", async ({ page }) => {
    const backend = await openWithFakeBackend(page, { lifecycle: "disconnected" });
    await page.locator("header").getByRole("button", { name: "Connect", exact: true }).click();
    await page.evaluate(() => {
      (window as unknown as { __fake: { options: { dropField?: string } } }).__fake.options.dropField = "paths";
    });
    await page.getByRole("dialog").getByRole("button", { name: "Confirm & Start" }).click();
    await page.locator("header").getByRole("button", { name: "Disconnect" }).click();
    await expect.poll(() => backend.tunnel()).toBe("disconnected");
  });

  test("UT-5 a screen that crashes leaves navigation and Disconnect working", async ({ page }) => {
    await openWithFakeBackend(page);
    // Settings chunks load on demand, so a failed download makes that screen throw.
    await page.route(/SettingsScreen/, (route) => route.abort());
    await nav(page, "Settings");
    await expect(page.locator("main").getByRole("alert")).toContainText("This screen could not be shown");
    await nav(page, "Overview");
    await expect(page.getByTestId("combined-download-speed")).toHaveText("72.0");
    await expect(page.locator("header").getByRole("button", { name: "Disconnect" })).toBeEnabled();
  });
});

test.describe("settings", () => {
  test("UT-7 the saved theme is used at startup and a later switch is kept", async ({ page }) => {
    const backend = await openWithFakeBackend(page, { theme: "light" });
    const dropField = (field?: string) =>
      page.evaluate((name) => {
        (window as unknown as { __fake: { options: { dropField?: string } } }).__fake.options.dropField = name;
      }, field);
    const html = page.locator("html");
    await expect(html).not.toHaveClass(/dark/);
    await page.getByRole("button", { name: "Switch to dark theme" }).click();
    await expect(html).toHaveClass(/dark/);
    await dropField("paths");
    await backend.push("connected");
    const recheck = page.getByRole("button", { name: "Recheck", exact: true }).first();
    await expect(recheck).toBeVisible();
    await dropField(undefined);
    await recheck.click();
    await expect(page.getByTestId("combined-download-speed")).toHaveText("72.0");
    await expect(html).toHaveClass(/dark/);
  });

  test("UT-7 path priority survives an unrelated settings save", async ({ page }) => {
    await page.goto("/");
    await nav(page, "Settings");
    const priority = page.getByLabel("Priority rank for WiFi", { exact: true });
    await priority.selectOption("5");
    await expect(priority).toHaveValue("5");
    await page.getByLabel("Inner MTU (576–1400 B)").fill("1300");
    await save(page).click();
    await expect(page.getByText("Saved", { exact: true })).toBeVisible();
    await expect(priority).toHaveValue("5");
  });

  test("UT-7 saving sends only the changed fields", async ({ page }) => {
    const backend = await openWithFakeBackend(page);
    await nav(page, "Settings");
    await reorder(page).fill("9");
    await save(page).click();
    await expect.poll(() => backend.args("ml_update_settings")).toEqual([
      { patch: { reorder_timeout_ms: 9 } },
    ]);
  });

  test("UT-8 typing a data cap sends one write with the final value", async ({ page }) => {
    const backend = await openWithFakeBackend(page);
    await nav(page, "Settings");
    await capField(page).pressSequentially("250", { delay: 30 });
    expect(await backend.count("ml_set_path_preference")).toBe(0);
    await capField(page).press("Enter");
    await expect.poll(() => backend.args("ml_set_path_preference")).toEqual([
      { patch: { selector: "0x0047008000000000", data_limit_gb: 250 } },
    ]);
    await nav(page, "Overview");
    expect(await backend.count("ml_set_path_preference")).toBe(1);
  });

  test("UT-8 an invalid data cap is not sent and Escape restores the old value", async ({ page }) => {
    const backend = await openWithFakeBackend(page);
    await nav(page, "Settings");
    await capField(page).fill("0");
    await capField(page).blur();
    await expect(capField(page)).toHaveAttribute("aria-invalid", "true");
    // Too large to be an exact byte count in JavaScript.
    await capField(page).fill("9000000");
    await capField(page).blur();
    await expect(capField(page)).toHaveAttribute("aria-invalid", "true");
    await capField(page).press("Escape");
    await expect(capField(page)).toHaveValue("");
    await capField(page).blur();
    expect(await backend.count("ml_set_path_preference")).toBe(0);
  });

  test("U10 unsaved edits survive navigation and are flagged", async ({ page }) => {
    await openWithFakeBackend(page);
    await nav(page, "Settings");
    await page.getByLabel("Server Host / IP").fill("198.51.100.7");
    await nav(page, "Overview");
    await expect(
      page.getByRole("navigation").getByRole("button", { name: "Settings, unsaved changes" }),
    ).toBeVisible();
    await nav(page, "Settings");
    await expect(page.getByLabel("Server Host / IP")).toHaveValue("198.51.100.7");
    await page.getByRole("button", { name: "Discard" }).click();
    await expect(page.getByLabel("Server Host / IP")).toHaveValue("127.0.0.1");
  });

  test("minimize to tray is shown as unavailable and disabled", async ({ page }) => {
    const backend = await openWithFakeBackend(page);
    await nav(page, "Settings");
    await expect(page.getByRole("switch", { name: "Minimize to tray" })).toBeDisabled();
    await expect(page.getByText("Not available yet")).toBeVisible();
    await expect(page.getByRole("switch", { name: "Auto-refresh adapter discovery" })).toBeEnabled();
    expect(await backend.count("ml_update_settings")).toBe(0);
  });

  test("U10 a blank timeout or an invalid server key is refused", async ({ page }) => {
    const backend = await openWithFakeBackend(page);
    await nav(page, "Settings");
    await reorder(page).fill("");
    await expect(reorder(page)).toHaveValue("");
    await save(page).click();
    await expect(page.getByRole("alert")).toContainText("Reorder timeout");
    await reorder(page).fill("5");
    await page.getByLabel("Pinned Server Static Public Key").fill("not a key");
    await save(page).click();
    await expect(page.getByRole("alert")).toContainText("public key");
    expect(await backend.count("ml_update_settings")).toBe(0);
  });
});
