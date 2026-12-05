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
  const context = await browser.newContext({ acceptDownloads: true });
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

  if (input.action === "feed") {
    const query = new URLSearchParams({
      token: input.body.token,
      starts_at: String(input.body.starts_at),
      ends_at: String(input.body.ends_at),
    });
    const subscriptionUrl = `${input.base_url}/__zelyra/calendar/feed?${query}`;
    const directResponse = await context.request.get(subscriptionUrl);
    assert.equal(directResponse.status(), 200, "direct feed subscription URL must load");
    assert.match(directResponse.headers()["content-type"] ?? "", /^text\/calendar/i);
    assert.match(directResponse.headers()["cache-control"] ?? "", /no-store/i);
    assert.equal(directResponse.headers()["referrer-policy"], "no-referrer");
    const directText = await directResponse.text();
    assert.match(directText, /BEGIN:VCALENDAR/);
    assert.match(directText, /SUMMARY:Busy/);
    assert.doesNotMatch(directText, /browser-private@example\.test/);

    await page.goto("about:blank");
    const downloadReady = page.waitForEvent("download");
    await page.goto(subscriptionUrl).catch((error) => {
      if (!String(error).includes("Download is starting")) throw error;
    });
    const download = await downloadReady;
    const downloadPath = await download.path();
    assert.ok(downloadPath, "Chromium should save the iCalendar response");
    const subscriptionText = readFileSync(downloadPath, "utf8");
    assert.match(subscriptionText, /BEGIN:VCALENDAR/);
    assert.match(subscriptionText, /SUMMARY:Busy/);
    assert.doesNotMatch(subscriptionText, /browser-private@example\.test/);
  }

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
