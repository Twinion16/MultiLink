import { expect, test } from "@playwright/test";

test.describe("MultiLink Desktop UI", () => {
  test("displays prominent DEMO DATA banner and overview metrics", async ({ page }) => {
    await page.goto("/");

    const banner = page.getByRole("region", { name: "Backend data source status" });
    await expect(banner).toContainText("DEMO DATA");

    await expect(page.getByRole("heading", { level: 1, name: "Overview" })).toBeVisible();
    await expect(page.getByTestId("combined-download-speed")).not.toHaveText("—");
    await expect(page.getByTestId("combined-upload-speed")).not.toHaveText("—");
    await expect(page.getByTestId("active-network-count")).toHaveText("3");
  });

  test("enforces connect dry-run confirmation dialog and honest disconnect state", async ({
    page,
  }) => {
    await page.goto("/");

    await page.getByRole("button", { name: "Disconnect" }).click();
    await expect(page.getByTestId("combined-download-speed")).toHaveText("—");
    await expect(page.getByTestId("combined-upload-speed")).toHaveText("—");
    await expect(page.getByTestId("active-network-count")).toHaveText("0");

    await page.getByRole("button", { name: "Connect", exact: true }).click();
    const dialog = page.getByRole("dialog");
    await expect(dialog).toBeVisible();
    await expect(dialog).toContainText("Confirm Multi-WAN Tunnel Connection");
    await expect(dialog).toContainText("Planned Actions");

    await dialog.getByRole("button", { name: "Confirm & Start" }).click();
    await expect(dialog).toBeHidden();
    await expect(page.getByRole("button", { name: "Disconnect" })).toBeVisible();
    await expect(page.getByTestId("active-network-count")).toHaveText("3");
  });

  test("navigates across all 5 screens and verifies interactive controls", async ({ page }) => {
    await page.goto("/");

    // Connections screen
    await page.getByRole("button", { name: "Connections" }).click();
    await expect(page.getByRole("heading", { level: 1, name: "Connections" })).toBeVisible();
    await expect(page.getByTestId("connection-card-10")).toContainText("WiFi");
    await expect(page.getByTestId("connection-card-22")).toContainText("USB Tether A");
    await expect(page.getByTestId("connection-card-25")).toContainText("USB Tether B");
    await expect(page.getByTestId("connection-card-12")).toContainText("Ethernet");

    // Filter USB Tether
    await page.getByRole("button", { name: "USB Tether" }).click();
    await expect(page.getByTestId("connection-card-22")).toBeVisible();
    await expect(page.getByTestId("connection-card-10")).toBeHidden();

    // Switch scenario to duplicate subnet warning
    await page.getByLabel("Demo scenario").selectOption("duplicate-subnet");
    await expect(page.getByRole("alert")).toContainText("192.168.42.0/24");

    // Restore 4-path scenario and show all
    await page.getByLabel("Demo scenario").selectOption("multi-wan-4path");
    await page.getByRole("button", { name: "All" }).click();

    // Manual class override on WiFi card
    const wifiCard = page.getByTestId("connection-card-10");
    await wifiCard.getByRole("button", { name: "Class" }).click();
    await wifiCard.getByLabel("Override class for WiFi").selectOption("ethernet");
    await wifiCard.getByRole("button", { name: "Apply" }).click();
    await expect(wifiCard).toContainText("Ethernet");

    // Analytics screen
    await page.getByRole("button", { name: "Analytics" }).click();
    await expect(page.getByRole("heading", { level: 1, name: "Analytics" })).toBeVisible();
    await expect(page.getByRole("img", { name: /Aggregate download and upload/ })).toBeVisible();
    await page.getByRole("tab", { name: "5m", exact: true }).click();
    await expect(page.getByText("Window: 5m")).toBeVisible();

    // Settings screen
    await page.getByRole("button", { name: "Settings" }).click();
    await expect(page.getByRole("heading", { level: 1, name: "Settings" })).toBeVisible();
    await expect(page.getByRole("button", { name: /Provision PSK via Service/ })).toBeDisabled();

    const mtuInput = page.getByLabel("Inner MTU (576–1400 B)");
    await mtuInput.fill("400");
    await page.getByRole("button", { name: "Save Changes" }).click();
    await expect(page.getByRole("alert")).toContainText("576 and 1400");

    await mtuInput.fill("1360");
    await page.getByRole("button", { name: "Save Changes" }).click();
    await expect(page.getByText("Saved", { exact: true })).toBeVisible();

    // Diagnostics screen
    await page.getByRole("button", { name: "Diagnostics" }).click();
    await expect(page.getByRole("heading", { level: 1, name: "Diagnostics" })).toBeVisible();
    await expect(page.getByText("Backend Health & Doctor Checks")).toBeVisible();

    await page.getByRole("button", { name: "Export Redacted Bundle" }).click();
    const diagDialog = page.getByRole("dialog");
    await expect(diagDialog).toContainText("Redacted Diagnostic Bundle Preview");
    await expect(diagDialog).toContainText("psk_material");
    await diagDialog.getByRole("button", { name: "Close dialog" }).click();
  });

  test("honestly disables live controls when Tauri IPC backend is unavailable", async ({ page }) => {
    await page.goto("/");

    await page.getByLabel("Backend data adapter").selectOption("tauri-ipc");
    const banner = page.getByRole("region", { name: "Backend data source status" });
    await expect(banner).toContainText("BACKEND UNAVAILABLE");

    await expect(page.getByRole("button", { name: "Connect Unavailable" })).toBeDisabled();
    await expect(page.getByTestId("combined-download-speed")).toHaveText("—");
    await expect(page.getByTestId("active-network-count")).toHaveText("0");
  });

  test("supports dark/light theme switching and responsive keyboard navigation", async ({
    page,
  }) => {
    await page.setViewportSize({ width: 920, height: 660 });
    await page.goto("/");

    await expect(page.locator("html")).toHaveClass(/dark/);
    await page.getByRole("button", { name: /Switch to light theme/ }).click();
    await expect(page.locator("html")).not.toHaveClass(/dark/);

    // Keyboard navigation from Connections link
    const connectionsBtn = page.getByRole("button", { name: "Connections" });
    await connectionsBtn.focus();
    await expect(connectionsBtn).toBeFocused();
    await page.keyboard.press("Enter");
    await expect(connectionsBtn).toHaveAttribute("aria-current", "page");
  });
});
