import assert from "node:assert/strict";
import { existsSync, readFileSync } from "node:fs";
import { chromium } from "playwright";

const input = JSON.parse(readFileSync(0, "utf8"));
assert.match(input.base_url, /^http:\/\/127\.0\.0\.1:\d+$/);
assert.ok(["acceptance", "denied", "audit_failure"].includes(input.mode));

const bundled = chromium.executablePath();
const browser = await chromium.launch({
  headless: true,
  ...(existsSync(bundled) ? {} : { executablePath: "/usr/bin/chromium" }),
  args: ["--no-sandbox"],
});

async function authenticatedPage(session) {
  const context = await browser.newContext();
  await context.addCookies([
    {
      name: "zelyra_session",
      value: session,
      url: input.base_url,
      httpOnly: true,
      sameSite: "Lax",
    },
  ]);
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  return { context, page };
}

try {
  if (input.mode === "denied") {
    const { context, page } = await authenticatedPage(input.denied_session);
    const response = await page.goto(`${input.base_url}/__zelyra/calendar/manage?tenant_id=7`);
    assert.equal(response.status(), 403, "a user without calendar.manage must be denied");
    await context.close();
    console.log(JSON.stringify({ status: response.status() }));
  } else {
    const { context, page } = await authenticatedPage(input.session);
    const response = await page.goto(`${input.base_url}/__zelyra/calendar/manage?tenant_id=7`);
    assert.equal(response.status(), 200, "the permitted calendar manager should load");

    if (input.mode === "audit_failure") {
      const failed = await page.evaluate(async () => {
        const response = await fetch("/__zelyra/calendar/manage/schedule?tenant_id=7", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({
            action: "add_weekly",
            room_id: 11,
            weekday: 4,
            starts_at: "09:00",
            ends_at: "10:00",
          }),
          credentials: "same-origin",
          cache: "no-store",
        });
        return response.status;
      });
      assert.equal(failed, 503, "a failed audit write must fail the schedule change");
      await context.close();
      console.log(JSON.stringify({ status: failed }));
    } else {
      const initialSchedule = await page.evaluate(async () => {
        const response = await fetch("/__zelyra/calendar/manage/schedule?tenant_id=7", {
          cache: "no-store",
          credentials: "same-origin",
          referrerPolicy: "same-origin",
        });
        return { status: response.status, text: await response.text() };
      });
      assert.equal(initialSchedule.status, 200, `schedule API failed: ${initialSchedule.text}`);
      await page.waitForFunction(() => document.querySelectorAll("#room-id option").length > 0);
      await page.selectOption("#room-id", "11");
      await page.locator('#weekly-form [name="weekday"]').fill("3");
      await page.locator('#weekly-form [name="starts_at"]').fill("14:00");
      await page.locator('#weekly-form [name="ends_at"]').fill("15:00");
      await page.getByRole("button", { name: "Add weekly rule" }).click();
      await page.waitForFunction(() => document.querySelector("#status").textContent.length > 0);
      assert.equal((await page.locator("#status").textContent()).trim(), "Weekly rule added.");
      const addedRule = page.locator("#weekly-rules tr").filter({ hasText: "14:00:00–15:00:00" });
      await addedRule.waitFor();
      const duplicateRule = await page.evaluate(async () => {
        const response = await fetch("/__zelyra/calendar/manage/schedule?tenant_id=7", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({
            action: "add_weekly",
            room_id: 11,
            weekday: 3,
            starts_at: "14:30",
            ends_at: "15:30",
          }),
          credentials: "same-origin",
        });
        return response.status;
      });
      assert.equal(duplicateRule, 409, "overlapping weekly rules must be refused");

      await page.locator('#exception-form [name="on_date"]').fill("2026-12-10");
      await page.locator('#exception-form [name="windows"]').fill("");
      await page.getByRole("button", { name: "Save date override" }).click();
      await page.getByText("Date marked closed.").waitFor();
      const closedDate = page.locator("#date-exceptions tr").filter({ hasText: "2026-12-10" });
      assert.match(await closedDate.innerText(), /Closed/);
      await page.getByRole("button", { name: "Clear override for this date" }).click();
      await page.waitForFunction(() => document.querySelector("#status").textContent !== "Date marked closed.");
      assert.equal((await page.locator("#status").textContent()).trim(), "Date override cleared.");
      await assert.rejects(() => page.locator("#date-exceptions tr").filter({ hasText: "2026-12-10" }).waitFor({ timeout: 500 }));

      await addedRule.getByRole("button", { name: "Disable" }).click();
      await page.locator("#weekly-rules tr").filter({ hasText: "14:00:00–15:00:00" }).getByText("Disabled").waitFor();

      const deniedTenant = await page.evaluate(async () => {
        const response = await fetch("/__zelyra/calendar/manage/schedule?tenant_id=9", {
          cache: "no-store",
          credentials: "same-origin",
          referrerPolicy: "same-origin",
        });
        return response.status;
      });
      assert.equal(deniedTenant, 403, "the tenant selector must be revalidated against membership");
      const rejectedTenantBody = await page.evaluate(async () => {
        const response = await fetch("/__zelyra/calendar/manage/schedule?tenant_id=7", {
          method: "POST",
          headers: { "content-type": "application/json" },
          body: JSON.stringify({
            action: "add_weekly",
            tenant_id: 9,
            room_id: 11,
            weekday: 4,
            starts_at: "09:00",
            ends_at: "10:00",
          }),
          credentials: "same-origin",
        });
        return response.status;
      });
      assert.equal(rejectedTenantBody, 400, "the mutation body must reject caller-supplied tenant IDs");
      const foreignResource = await page.evaluate(async () => {
        const response = await fetch("/__zelyra/calendar/manage/schedule?tenant_id=7&room_id=99", {
          cache: "no-store",
          credentials: "same-origin",
          referrerPolicy: "same-origin",
        });
        return response.status;
      });
      assert.equal(foreignResource, 400, "a resource owned by a different tenant must not be readable");
      await context.close();
      console.log(JSON.stringify({ status: "accepted" }));
    }
  }
} finally {
  await browser.close();
}
