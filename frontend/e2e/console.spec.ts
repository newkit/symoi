import { expect, test } from "@playwright/test";

// Console: an ssh session in the browser against the disposable SSH container
// (`make target`, SYMO_TEST_TARGET=host:port:user:password). The server is
// created disabled (no scheduled tasks) and deleted afterwards, so no
// production server is touched.

const target = process.env.SYMO_TEST_TARGET;

test("operators open an ssh console on a server", async ({ page }) => {
  test.skip(!target, "SYMO_TEST_TARGET not set");
  const [host, port, username, password] = target!.split(":");
  const H = { "X-Symoi": "1" };
  const created = await page.request.post("/api/servers", {
    headers: H,
    data: { name: `symoi-e2e-console-${Date.now()}`, hostname: host, port: Number(port), username, auth_method: "password", password, enabled: false },
  });
  expect(created.ok()).toBeTruthy();
  const server = await created.json();
  try {
    await page.goto(`/servers/${server.id}`);
    const link = page.getByRole("link", { name: "Console" });
    await expect(link).toHaveAttribute("target", "_blank");
    await page.goto(`/console/${server.id}`);
    await expect(page.getByRole("heading", { name: `Console · ${server.name}` })).toBeVisible();
    await expect(page.getByText(`${username}@${host}:${port}`)).toBeVisible();
    await page.getByRole("button", { name: "Connect" }).click();
    await expect(page.getByTestId("console-state")).toHaveText("connected", { timeout: 20_000 });
    const term = page.getByTestId("console-terminal");
    await term.click();
    await page.keyboard.type("echo e2e-$((6*7))\n");
    await expect(term).toContainText("e2e-42", { timeout: 15_000 });
    await page.keyboard.type("exit\n");
    await expect(term).toContainText("session ended, exit code 0", { timeout: 15_000 });
    await expect(page.getByRole("button", { name: "Reconnect" })).toBeVisible();
    // both ends are in the audit log
    const audit = await (await page.request.get("/api/audit")).json();
    const mine = audit.filter((e: { detail: string }) => e.detail.startsWith(server.name)).map((e: { action: string }) => e.action);
    expect(mine).toEqual(expect.arrayContaining(["console_opened", "console_closed"]));
  } finally {
    await page.request.delete(`/api/servers/${server.id}`, { headers: H });
  }
});
