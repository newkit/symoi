import { expect, test } from "@playwright/test";

// Switches: add one in the device dialog, test the SNMP connection, poll it
// and read the SNMP tab. The "switch" is the SNMP agent of the disposable test
// target (`make target`, SYMO_TEST_SNMP=127.0.0.1:1161, community symoi-test);
// the device is created disabled and deleted afterwards.

const snmp = process.env.SYMO_TEST_SNMP;
const H = { "X-Symoi": "1" };

test("admins add a switch with SNMP and see its ports", async ({ page }) => {
  test.setTimeout(180_000); // the SNMP run may wait for a free executor slot
  test.skip(!snmp, "SYMO_TEST_SNMP not set");
  const [host, port] = snmp!.split(":");
  const name = `symoi-e2e-switch-${Date.now()}`;
  let id: number | undefined;
  try {
    await page.goto("/servers");
    await expect(page.getByRole("heading", { name: "Devices", exact: true })).toBeVisible();
    await page.getByRole("button", { name: "Add device" }).click();
    const dialog = page.getByRole("dialog");
    await dialog.getByText("Switch (SNMP)").click();
    await expect(dialog.getByLabel("User", { exact: true })).toHaveCount(0); // no SSH login for switches
    await dialog.getByLabel("Name", { exact: true }).fill(name);
    await dialog.getByLabel("Hostname / IP").fill(host);
    await dialog.getByLabel("Platform").selectOption("fs_fsos");
    await dialog.getByLabel("SNMP port").fill(port);
    await dialog.getByText("Use the global default community").click();
    // own community required now
    await dialog.getByText("Enabled", { exact: true }).click();
    await dialog.getByRole("button", { name: "Add device" }).click();
    await expect(dialog.getByText("Enter a community string or use the global default")).toBeVisible();
    await dialog.getByLabel("Community", { exact: true }).fill("with space");
    await dialog.getByRole("button", { name: "Add device" }).click();
    await expect(dialog.getByText(/Community: 1–64 printable characters/)).toBeVisible();
    await dialog.getByLabel("Community", { exact: true }).fill("symoi-test");
    await dialog.getByRole("button", { name: "Add device" }).click();
    await expect(dialog).toHaveCount(0);

    const list = await (await page.request.get("/api/servers")).json();
    const sw = list.find((s: { name: string }) => s.name === name);
    id = sw.id;
    expect(sw).toMatchObject({ device_type: "switch", platform: "fs_fsos", enabled: false, capabilities: ["switch", "snmp"] });
    expect(sw.snmp).toMatchObject({ version: "2c", port: Number(port), community_set: true });
    expect(JSON.stringify(list)).not.toContain("symoi-test");

    // list: type column, filter
    const row = page.getByRole("row", { name: new RegExp(`^${name}`) });
    await expect(row).toContainText("switch");
    await expect(row).toContainText("SNMP v2c");
    await page.getByLabel("Device type").selectOption("server");
    await expect(row).toHaveCount(0);
    await page.getByLabel("Device type").selectOption("switch");
    await expect(row).toBeVisible();

    // connection test over SNMP
    await row.getByTitle("Test connection").click();
    await expect(page.getByText(`${name}: connection OK`)).toBeVisible({ timeout: 45_000 });

    // poll it: only the SNMP task applies
    const queued = await (await page.request.post(`/api/servers/${id}/run`, { headers: H, data: {} })).json();
    expect(queued.queued).toBe(1);
    await expect
      .poll(async () => (await (await page.request.get(`/api/servers/${id}/status`)).json()).latest.snmp?.data?.available, { timeout: 120_000 })
      .toBe(true);
    await page.goto(`/servers/${id}`);
    await expect(page.getByText(`Switch · ${host} · SNMP v2c`)).toBeVisible();
    await expect(page.getByRole("link", { name: "Console" })).toHaveCount(0);
    await expect(page.getByRole("tab", { name: "Overview" })).toHaveCount(0);
    await expect(page.getByText("test-switch")).toBeVisible(); // sysName, the SNMP tab opens first
    await expect(page.getByText("Lab rack 1")).toBeVisible();
    await expect(page.getByRole("cell", { name: "lo", exact: true })).toBeVisible();
  } finally {
    if (id) await page.request.delete(`/api/servers/${id}`, { headers: H });
  }
});

test("admins set the global default SNMP community", async ({ page }) => {
  const before = await (await page.request.get("/api/settings/snmp")).json();
  test.skip(before.community_set, "a default community is configured – not touched");
  await page.goto("/settings");
  const section = page.locator("section", { has: page.getByRole("heading", { name: "SNMP" }) });
  await section.getByLabel("Default community").fill("bad value");
  await expect(section.getByRole("button", { name: "Save" })).toBeDisabled();
  await section.getByLabel("Default community").fill("e2e-default-ro");
  await section.getByRole("button", { name: "Save" }).click();
  await expect(page.getByText("Default community saved")).toBeVisible();
  await expect(section.getByLabel("Default community")).toHaveAttribute("placeholder", "•••••••• (set)");
  expect(await (await page.request.get("/api/settings/snmp")).text()).not.toContain("e2e-default-ro");
  await section.getByRole("button", { name: "Remove" }).click();
  await expect(page.getByText("Default community removed")).toBeVisible();
  expect((await (await page.request.get("/api/settings/snmp")).json()).community_set).toBe(false);
});
