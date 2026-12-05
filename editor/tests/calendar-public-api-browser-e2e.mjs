import assert from "node:assert/strict";
import { readFileSync, existsSync } from "node:fs";
import { chromium } from "playwright";

const input = JSON.parse(readFileSync(0, "utf8"));
assert.match(input.base_url, /^http:\/\/127\.0\.0\.1:\d+$/);
assert.ok(["book", "reschedule", "feed", "cancel"].includes(input.action));
const bundled = chromium.executablePath();
const browser = await chromium.launch({
  headless: true,
  ...(existsSync(bundled) ? {} : { executablePath: "/usr/bin/chromium" }),
  args: ["--no-sandbox"],
});

try {
  const context = await browser.newContext();
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  await page.goto(`${input.base_url}/__zelyra/calendar/book`, {
    waitUntil: "domcontentloaded",
  });
  const response = await page.evaluate(async ({ action, body }) => {
    const response = await fetch(`/__zelyra/calendar/${action}`, {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify(body),
      cache: "no-store",
      credentials: "omit",
    });
    return {
      status: response.status,
      contentType: response.headers.get("content-type") ?? "",
      text: await response.text(),
    };
  }, { action: input.action, body: input.body });

  const expectedStatus = input.action === "book" ? 201 : 200;
  assert.equal(response.status, expectedStatus, `unexpected ${input.action} status`);
  if (input.action === "feed") {
    assert.match(response.contentType, /^text\/calendar/i);
    assert.match(response.text, /BEGIN:VCALENDAR/);
    assert.match(response.text, /SUMMARY:Busy/);
    assert.doesNotMatch(response.text, /browser-private@example\.test/);
    const eventCount = (response.text.match(/BEGIN:VEVENT/g) ?? []).length;
    console.log(JSON.stringify({ event_count: eventCount }));
  } else {
    const result = JSON.parse(response.text);
    if (input.action === "book") {
      assert.ok(Number.isSafeInteger(result.booking_id) && result.booking_id > 0);
      console.log(JSON.stringify({ booking_id: result.booking_id }));
    } else if (input.action === "reschedule") {
      assert.equal(result.rescheduled, true);
      console.log(JSON.stringify({ rescheduled: true }));
    } else {
      assert.equal(result.cancelled, true);
      console.log(JSON.stringify({ cancelled: true }));
    }
  }
} finally {
  await browser.close();
}
