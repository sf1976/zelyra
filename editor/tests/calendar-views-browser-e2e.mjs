import assert from "node:assert/strict";
import { existsSync } from "node:fs";
import { chromium } from "playwright";

const base = process.argv[2];
assert.ok(base?.startsWith("http://127.0.0.1:"));
const bundled = chromium.executablePath();
const browser = await chromium.launch({
  headless: true,
  ...(existsSync(bundled) ? {} : { executablePath: "/usr/bin/chromium" }),
  args: ["--no-sandbox"],
});
try {
  const context = await browser.newContext({ javaScriptEnabled: false });
  await context.addCookies([{ name: "zelyra_session", value: "cal-one", url: base, httpOnly: true, sameSite: "Lax" }]);
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  const path = "/__zelyra/calendar/view?tenant_id=11&calendar=RoomCalendar&view=day&date=2026-12-04";
  const response = await page.goto(base + path);
  assert.equal(response.status(), 200, await response.text());
  assert.match(await page.locator("body").innerText(), /booking #/);
  assert.doesNotMatch(await page.locator("body").innerText(), /secret-customer|other-tenant|cancelled@example/);
  for (const [label, expected] of [["Month", "Month overview"], ["Week", "Week overview"], ["Day", "Day schedule"], ["List", "From 2026-12-04"]]) {
    await page.getByRole("link", { name: label, exact: true }).click();
    assert.match(await page.locator("body").innerText(), new RegExp(expected));
    assert.equal(await page.getByRole("link", { name: label, exact: true }).getAttribute("aria-current"), "page");
  }
  await page.getByRole("link", { name: "Print", exact: true }).click();
  assert.equal(await page.getByRole("navigation", { name: "Calendar views" }).count(), 0);
  assert.match(await page.locator("body").innerText(), /booking #/);
  const forbidden = await context.request.get(base + "/__zelyra/calendar/view?tenant_id=12&calendar=RoomCalendar&view=day&date=2026-12-04", { headers: { origin: base } });
  assert.equal(forbidden.status(), 403);
  const feed = await context.request.get(base + path + "&format=ical", { headers: { origin: base } });
  assert.equal(feed.status(), 200);
  assert.match(feed.headers()["content-type"] ?? "", /^text\/calendar/i);
  assert.match(await feed.text(), /BEGIN:VCALENDAR/);
  console.log("calendar views, print and tenant isolation passed in Chromium without JavaScript");
} finally {
  await browser.close();
}
