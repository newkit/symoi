import { expect, test, type Page } from "@playwright/test";

// Read-only smoke tests against a running instance. Servers are discovered
// through the API, so the tests work on any installation; parts without a
// matching server (no PBS, no Proxmox VE) are skipped.

interface Server { id: number; name: string; capabilities: string[] | null; enabled: boolean }

async function servers(page: Page): Promise<Server[]> {
  const r = await page.request.get("/api/servers");
  expect(r.ok()).toBeTruthy();
  return r.json();
}

async function status(page: Page, id: number) {
  const r = await page.request.get(`/api/servers/${id}/status`);
  expect(r.ok()).toBeTruthy();
  return r.json();
}

/** Guest cell of the coverage table: name followed by its type (VM, container, template). */
const guestCell = (name: string) => new RegExp(`^${name.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")} (VM|container|template)$`);

/** Fail on uncaught exceptions and console errors of the page. */
function watchErrors(page: Page): string[] {
  const errors: string[] = [];
  page.on("pageerror", (e) => errors.push(`pageerror: ${e.message}`));
  page.on("console", (m) => {
    if (m.type() === "error") errors.push(`console: ${m.text()}`);
  });
  return errors;
}

test("status page lists the servers and shows the version", async ({ page }) => {
  const errors = watchErrors(page);
  const list = await servers(page);
  const version = await (await page.request.get("/api/version")).json();
  await page.goto("/");
  for (const s of list.filter((x) => x.enabled).slice(0, 5)) {
    await expect(page.getByText(s.name, { exact: true }).first()).toBeVisible();
  }
  await expect(page.getByText(new RegExp(`${version.version.replace(/\./g, "\\.")}`)).first()).toBeVisible();
  expect(errors).toEqual([]);
});

test("every server detail page renders its tabs", async ({ page }) => {
  const errors = watchErrors(page);
  for (const s of (await servers(page)).slice(0, 10)) {
    await page.goto(`/servers/${s.id}`);
    await expect(page.getByRole("heading", { name: s.name })).toBeVisible();
    await expect(page.getByRole("tab", { name: "Overview" })).toBeVisible();
    // capability tabs follow the capabilities
    const caps = s.capabilities ?? [];
    await expect(page.getByRole("tab", { name: "Backup Server" })).toHaveCount(caps.includes("pbs") ? 1 : 0);
    if (caps.length) await expect(page.getByRole("tab", { name: "Proxmox VE" })).toHaveCount(caps.includes("proxmox") ? 1 : 0);
  }
  expect(errors).toEqual([]);
});

test("Proxmox Backup Server tab", async ({ page }) => {
  const errors = watchErrors(page);
  const pbs = (await servers(page)).find((s) => s.capabilities?.includes("pbs"));
  test.skip(!pbs, "no server with the pbs capability");
  const st = await status(page, pbs!.id);
  test.skip(!st.latest.pbs, "no PBS data collected yet");
  const data = st.latest.pbs.data;
  await page.goto(`/servers/${pbs!.id}`);
  await expect(page.getByText("Backup Server", { exact: true }).first()).toBeVisible(); // overview tile
  await page.getByRole("tab", { name: "Backup Server" }).click();
  await expect(page).toHaveURL(/tab=pbs/);
  await expect(page.getByText(/^Proxmox Backup Server · updated/)).toBeVisible();
  await expect(page.getByText(`Datastores (${data.datastores.length})`)).toBeVisible();
  for (const ds of data.datastores) await expect(page.getByRole("cell", { name: new RegExp(`^${ds.name}`) }).first()).toBeVisible();
  await expect(page.getByText(`Backup groups (${data.groups.length})`)).toBeVisible();
  if (data.fingerprint) await expect(page.getByText(data.fingerprint)).toBeVisible();
  await page.screenshot({ path: "test-results/pbs-tab.png", fullPage: true });
  expect(errors).toEqual([]);
});

test("backup coverage in the Proxmox VE tab", async ({ page }) => {
  const errors = watchErrors(page);
  let found: { s: Server; st: any } | undefined;
  for (const s of (await servers(page)).filter((x) => x.capabilities?.includes("proxmox"))) {
    const st = await status(page, s.id);
    if (st.latest.backup_coverage) {
      found = { s, st };
      break;
    }
  }
  test.skip(!found, "no Proxmox VE server with backup coverage data");
  const c = found!.st.latest.backup_coverage.data;
  await page.goto(`/servers/${found!.s.id}?tab=proxmox`);
  const section = page.locator("section", { has: page.getByText(/^Backup coverage · /) });
  await expect(section).toBeVisible();
  for (const st of c.storages) {
    if (st.pbs_server) await expect(section.getByText(`${st.pbs_server} (matched by ${st.matched_by})`).first()).toBeVisible();
  }
  // the guests of this node are listed; all nodes after switching
  const own = c.guests.filter((g: { node: string }) => !c.node || g.node === c.node);
  if (own.length) await expect(section.getByRole("cell", { name: guestCell(own[0].name) }).first()).toBeVisible();
  const other = c.guests.find((g: { node: string }) => c.node && g.node !== c.node);
  if (other) {
    await expect(section.getByRole("cell", { name: guestCell(other.name) })).toHaveCount(0);
    await section.getByLabel("all nodes of the cluster").check();
    await expect(section.getByRole("cell", { name: guestCell(other.name) }).first()).toBeVisible();
  }
  await page.screenshot({ path: "test-results/backup-coverage.png", fullPage: true });
  expect(errors).toEqual([]);
});

test("Services and Disk health tabs on a Linux server", async ({ page }) => {
  const errors = watchErrors(page);
  const linux = (await servers(page)).find((s) => s.capabilities?.includes("linux"));
  test.skip(!linux, "no server with the linux capability");
  const st = await status(page, linux!.id);
  await page.goto(`/servers/${linux!.id}`);
  await page.getByRole("tab", { name: "Services" }).click();
  await expect(page).toHaveURL(/tab=services/);
  const sv = st.latest.services?.data;
  if (!sv) await expect(page.getByText("No service data collected yet")).toBeVisible();
  else if (!sv.available) await expect(page.getByText("systemd is not used on this server")).toBeVisible();
  else {
    await expect(page.getByText(/^Failed units \(\d+\) · system/)).toBeVisible();
    for (const u of sv.failed) await expect(page.getByRole("cell", { name: new RegExp(`^${u.unit.replace(/[.*+?^${}()|[\]\\]/g, "\\$&")}`) }).first()).toBeVisible();
  }
  await page.getByRole("tab", { name: "Disk health" }).click();
  await expect(page).toHaveURL(/tab=disk_health/);
  const dh = st.latest.disk_health?.data;
  if (!dh) await expect(page.getByText("No disk health data collected yet")).toBeVisible();
  else {
    await expect(page.getByText(new RegExp(`^Disks \\(${dh.disks.length}\\) · updated`))).toBeVisible();
    if (dh.md.length) await expect(page.getByText(`Software RAID (${dh.md.length})`)).toBeVisible();
    if (dh.zpools.length) await expect(page.getByText(`ZFS pools (${dh.zpools.length})`)).toBeVisible();
  }
  await page.screenshot({ path: "test-results/disk-health-tab.png", fullPage: true });
  expect(errors).toEqual([]);
});
