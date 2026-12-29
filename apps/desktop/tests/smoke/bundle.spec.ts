import { readFileSync } from "node:fs";
import { expect, test } from "@playwright/test";

const csp = (
  JSON.parse(readFileSync("src-tauri/tauri.conf.json", "utf8")) as {
    app: { security: { csp: string } };
  }
).app.security.csp;

test("production bundle renders every screen under the Tauri CSP", async ({ page }) => {
  const problems: string[] = [];
  page.on("pageerror", (err) => problems.push(err.message));
  page.on("console", (msg) => {
    if (msg.type() === "error") problems.push(msg.text());
  });
  await page.addInitScript(() => {
    document.addEventListener("securitypolicyviolation", (event) => {
      console.error(`CSP violation: ${event.violatedDirective} ${event.blockedURI}`);
    });
  });

  const response = await page.goto("/");
  expect(response?.headers()["content-security-policy"]).toBe(csp);

  for (const name of ["Overview", "Connections", "Analytics", "Settings", "Diagnostics"]) {
    await page.getByRole("button", { name, exact: true }).click();
    await expect(page.getByRole("heading", { level: 1, name })).toBeVisible();
    await expect(page.locator("main")).not.toBeEmpty();
  }
  await page.evaluate(() => document.fonts.ready);
  expect(problems).toEqual([]);
});

test("production bundle does not ship the demo data source", async ({ page }) => {
  await page.goto("/");
  await expect(page.getByRole("region", { name: "Backend data source status" })).toContainText(
    "BACKEND UNAVAILABLE",
  );
  await expect(page.getByLabel("Backend data adapter")).toHaveCount(0);
  await expect(page.getByLabel("Demo scenario")).toHaveCount(0);
});
