import { expect, test } from "@playwright/test";

// Settings → Notifications: create, test, edit and delete a channel. The
// webhook points to a closed local port, so the test message fails (nothing
// leaves the machine) and the failure shows up in the delivery log.

test("admins manage notification channels", async ({ page }) => {
  const name = `symoi-e2e-channel-${Date.now()}`;
  try {
    await page.goto("/settings");
    const section = page.locator("section", { has: page.getByRole("heading", { name: "Notifications" }) });
    await section.getByRole("button", { name: "Add channel" }).click();
    const dialog = page.getByRole("dialog");
    await dialog.getByLabel("Name *").fill(name);
    await dialog.getByLabel("Type").selectOption("webhook");
    // Save stays disabled until the required URL is set
    await expect(dialog.getByText("Required: URL")).toBeVisible();
    await expect(dialog.getByRole("button", { name: "Save" })).toBeDisabled();
    await dialog.getByLabel("URL *").fill("http://127.0.0.1:9/symoi");
    await dialog.getByLabel("Authorization header", { exact: true }).fill("Bearer e2e-secret");
    await dialog.getByLabel("Notify about").selectOption("critical");
    await dialog.getByLabel("Quiet hours from").fill("22:00");
    await expect(dialog.getByText("quiet hours need a start and an end")).toBeVisible();
    await dialog.getByLabel("to", { exact: true }).fill("07:00");
    await dialog.getByRole("button", { name: "Save" }).click();

    const row = section.getByRole("row", { name: new RegExp(`^${name}`) }); // the channel table (log rows start with the time)
    await expect(row).toContainText("127.0.0.1:9");
    await expect(row).toContainText("critical only · recovery · quiet 22:00–07:00");

    // the secret is never sent to the browser
    const list = await (await page.request.get("/api/notifications/channels")).text();
    expect(list).not.toContain("e2e-secret");
    expect(list).toContain('"secrets_set":["authorization"]');

    // test message: fails (closed port), logged
    await row.getByTitle("Send a test message").click();
    await expect(page.getByText(new RegExp(`${name}: request failed`))).toBeVisible();
    const log = section.getByRole("row", { name: new RegExp(`${name}.*Symoi test notification`) });
    await expect(log).toContainText("failed");

    // edit: the stored secret is kept when the field stays empty
    await row.getByTitle("Edit").click();
    await expect(dialog.getByLabel("Authorization header", { exact: true })).toHaveAttribute("placeholder", "stored – leave empty to keep");
    await dialog.getByLabel("Notify about").selectOption("warning");
    await dialog.getByRole("button", { name: "Save" }).click();
    await expect(row).toContainText("warnings + critical");
    expect(await (await page.request.get("/api/notifications/channels")).text()).toContain('"secrets_set":["authorization"]');

    await row.getByTitle("Delete").click();
    await page.getByRole("dialog").getByRole("button", { name: "Delete", exact: true }).click();
    await expect(section.getByRole("row", { name: new RegExp(`^${name}`) })).toHaveCount(0);
    await page.screenshot({ path: "test-results/notifications.png", fullPage: true });
  } finally {
    // clean up after a failed run
    const r = await page.request.get("/api/notifications/channels");
    for (const ch of (await r.json()) as { id: number; name: string }[]) {
      if (ch.name.startsWith("symoi-e2e-")) await page.request.delete(`/api/notifications/channels/${ch.id}`, { headers: { "X-Symoi": "1" } });
    }
  }
});
