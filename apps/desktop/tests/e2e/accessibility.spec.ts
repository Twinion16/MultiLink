import { expect, test } from "@playwright/test";
import { audit } from "./support/audit";
import { openWithFakeBackend } from "./support/fake-backend";

const SCREENS = ["Overview", "Connections", "Analytics", "Settings", "Diagnostics"];
// Stops the endless pulse of transition badges, so colours can be measured.
test.use({ contextOptions: { reducedMotion: "reduce" } });

const nav = (name: string) => ({ name, exact: true });

for (const theme of ["dark", "light"] as const) {
  for (const width of [1280, 320]) {
    test.describe(`UT-12 ${theme} theme at ${width} px`, () => {
      test.beforeEach(async ({ page }) => {
        await page.setViewportSize({ width, height: 840 });
        await page.goto("/");
        if (theme === "light") {
          await page.getByRole("button", { name: "Switch to light theme" }).click();
        }
      });

      test("every screen passes the audit", async ({ page }) => {
        for (const screen of SCREENS) {
          await page.getByRole("button", nav(screen)).click();
          await expect(page.getByRole("heading", { level: 1, name: screen })).toBeVisible();
          await expect(page.locator("main [aria-busy]")).toHaveCount(0);
          await page.mouse.move(width - 1, 839);
          await page.keyboard.press("Escape");
          expect.soft(await audit(page), screen).toEqual([]);
        }
      });

      test("every demo state and dialog passes the audit", async ({ page }) => {
        const scenario = page.getByLabel("Demo scenario");
        for (const value of await scenario.locator("option").evaluateAll((all) =>
          all.map((option) => (option as HTMLOptionElement).value),
        )) {
          await scenario.selectOption(value);
          for (const screen of ["Overview", "Connections"]) {
            await page.getByRole("button", nav(screen)).click();
            await expect(page.locator("main [aria-busy]")).toHaveCount(0);
            await page.mouse.move(width - 1, 839);
            await page.keyboard.press("Escape");
            expect.soft(await audit(page), `${value}, ${screen}`).toEqual([]);
          }
        }
        await page.getByRole("button", nav("Diagnostics")).click();
        await page.getByRole("button", { name: /Export|Bundle/ }).first().click();
        await expect(page.getByRole("dialog")).toBeVisible();
        expect.soft(await audit(page), "export dialog").toEqual([]);
      });
    });
  }
}

test("settings keep each control beside its text at desktop width", async ({ page }) => {
  await page.goto("/");
  await page.getByRole("button", nav("Settings")).click();
  for (const [text, control] of [
    ["Bonding Mode", "Bonding mode"],
    ["IPv6 Leak Policy (v1)", "IPv6 leak policy"],
  ]) {
    const label = await page.getByText(text, { exact: true }).locator("..").boundingBox();
    const field = await page.getByLabel(control, { exact: true }).boundingBox();
    expect(field!.y, text).toBeLessThan(label!.y + label!.height);
  }
});

test.describe("UT-12 keyboard and screen reader", () => {
  for (const screen of SCREENS) {
    test(`Tab reaches every control on ${screen} with a visible focus ring`, async ({ page }) => {
      await page.goto("/");
      await page.getByRole("button", nav(screen)).click();
      await expect(page.locator("main [aria-busy]")).toHaveCount(0);
      const expected = await page.evaluate(() => {
        document.body.tabIndex = -1;
        document.body.focus();
        const controls = [
          ...document.querySelectorAll<HTMLElement>("button, input, select, a[href], [tabindex='0']"),
        ].filter((el) => el.tabIndex >= 0 && !el.matches("[role=tablist]") && !el.matches(":disabled") && el.checkVisibility());
        controls.forEach((el, index) => (el.dataset.stop = String(index)));
        return controls.length;
      });
      expect(expected).toBeGreaterThan(5);

      const reached = new Set<string>();
      const noRing: string[] = [];
      // Chrome adds a stop of its own for each scroll area.
      for (let i = 0; i < expected + 5 && reached.size < expected; i++) {
        await page.keyboard.press("Tab");
        const stop = await page.evaluate(() => {
          const el = document.activeElement as HTMLElement;
          const style = getComputedStyle(el);
          return {
            id: el.dataset.stop,
            html: el.outerHTML.slice(0, 80),
            ring: style.outlineStyle !== "none" && parseFloat(style.outlineWidth) >= 2,
          };
        });
        if (stop.id !== undefined) reached.add(stop.id);
        if (!stop.ring) noRing.push(stop.html);
      }
      expect(reached.size).toBe(expected);
      expect(noRing).toEqual([]);
    });
  }

  test("filter buttons say which one is on", async ({ page }) => {
    await page.goto("/");
    await page.getByRole("button", nav("Connections")).click();
    const filters = page.getByRole("group", { name: "Filter adapters" });
    await expect(filters.getByRole("button", nav("All"))).toHaveAttribute("aria-pressed", "true");
    await filters.getByRole("button", nav("Wi-Fi")).click();
    await expect(filters.getByRole("button", nav("Wi-Fi"))).toHaveAttribute("aria-pressed", "true");
    await expect(filters.getByRole("button", nav("All"))).toHaveAttribute("aria-pressed", "false");
    await expect(page.getByRole("status").filter({ hasText: /Showing \d+ of/ })).toBeVisible();

    await page.getByRole("button", nav("Diagnostics")).click();
    const logs = page.getByRole("group", { name: "Filter logs" });
    await logs.getByRole("button", nav("warn")).click();
    await expect(logs.getByRole("button", nav("warn"))).toHaveAttribute("aria-pressed", "true");
    await expect(logs.getByRole("button", nav("all"))).toHaveAttribute("aria-pressed", "false");
  });

  test("connection changes are announced", async ({ page }) => {
    const backend = await openWithFakeBackend(page);
    const announcement = page.getByTestId("connection-announcement");
    await expect(announcement).toHaveRole("status");
    await expect(announcement).toHaveText("Connection: Connected");
    await backend.push("reconnecting");
    await expect(announcement).toHaveText("Connection: Reconnecting");
    await backend.push("disconnected");
    await expect(announcement).toHaveText("Connection: Disconnected");
  });

  test("chart values can be read with the arrow keys", async ({ page }) => {
    await page.goto("/");
    await page.getByRole("button", nav("Analytics")).click();
    for (const name of [/^Aggregate download and upload/, /^Per-path latency/]) {
      const chart = page.getByRole("slider", { name });
      await chart.focus();
      await expect(chart).toHaveAttribute("aria-valuetext", /^Now: .*\d/);
      await page.keyboard.press("ArrowLeft");
      await expect(chart).toHaveAttribute("aria-valuetext", /seconds ago: .*\d/);
      await page.keyboard.press("End");
      await expect(chart).toHaveAttribute("aria-valuetext", /^Now: /);
      await page.keyboard.press("Home");
      await expect(chart).toHaveAttribute("aria-valuenow", "0");
    }
    await expect(page.getByRole("img", { name: /availability: \d+% ready, now /i }).first()).toBeVisible();
  });

  test("a chart reading survives a switch to a shorter window", async ({ page }) => {
    await page.goto("/");
    await page.getByRole("button", nav("Analytics")).click();
    await page.getByRole("tab", nav("15m")).click();
    const chart = page.getByRole("slider", { name: /^Aggregate download/ });
    await chart.focus();
    await page.keyboard.press("ArrowLeft");
    await page.getByRole("tab", nav("1m")).click();
    await expect(chart).toHaveAttribute("aria-valuetext", /\d/);
  });
});
