import { defineConfig } from "@playwright/test";

export default defineConfig({
  testDir: "./tests/smoke",
  testMatch: "host.spec.ts",
  forbidOnly: !!process.env.CI,
  workers: 1,
  timeout: 90000,
  reporter: "list",
});
