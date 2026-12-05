import assert from "node:assert/strict";
import { readFileSync, existsSync } from "node:fs";
import { chromium } from "playwright";

const input = JSON.parse(readFileSync(0, "utf8"));
assert.match(input.base_url, /^http:\/\/127\.0\.0\.1:\d+$/);
assert.ok(["booking", "cancellation", "rescheduling"].includes(input.action));
assert.match(input.token, /^[A-Za-z0-9-]{72}$/);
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
  const requestedUrls = [];
  page.on("request", (request) => requestedUrls.push(request.url()));
  const link = `${input.base_url}/__zelyra/calendar/public#${input.action}=${encodeURIComponent(input.token)}`;
  const pageResponse = await page.goto(link, { waitUntil: "domcontentloaded" });
  assert.equal(pageResponse.status(), 200);
  assert.match(pageResponse.headers()["cache-control"] ?? "", /no-store/i);
  assert.equal(pageResponse.headers()["referrer-policy"], "no-referrer");
  assert.match(pageResponse.headers()["content-security-policy"] ?? "", /script-src 'self'/);
  await page.getByRole("heading", { name: "Calendar request" }).waitFor();
  assert.equal(await page.evaluate(() => location.hash), "", "the UI should remove the token from browser history after reading it");
  assert.ok(!page.url().includes(input.token));

  const form = page.locator(`form[data-calendar-action="${input.action}"]`);
  if (input.action !== "cancellation") {
    const iso = (millis) => new Date(millis).toISOString().replace(".000Z", "Z");
    if (input.action === "rescheduling") {
      await form.locator("[name=starts_at]").fill(iso(input.starts_at));
      await form.locator("[name=ends_at]").fill(iso(input.ends_at));
    }
  }
  if (input.action === "booking") {
    await form.locator("[name=customer_email]").fill("calendar-ui@example.test");
    await form.locator("[name=units]").fill("1");
    await form.locator("[name=local_date]").fill(new Date(input.starts_at).toISOString().slice(0, 10));
    await page.evaluate(async (token) => {
      const response = await fetch("/__zelyra/calendar/slots", {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ token, local_date: "2024-02-31", duration_minutes: 60, units: 1 }),
      });
      window.invalidSlotDateStatus = response.status;
    }, input.token);
    assert.equal(await page.evaluate(() => window.invalidSlotDateStatus), 400, "invalid local dates must be rejected by the slot API");
    const slotsResponsePromise = page.waitForResponse((response) =>
      response.url().endsWith("/__zelyra/calendar/slots") && response.request().method() === "POST",
    );
    await form.getByRole("button", { name: /find available times/i }).click();
    const slotsResponse = await slotsResponsePromise;
    assert.equal(slotsResponse.status(), 200);
    const slotData = await slotsResponse.json();
    assert.equal(slotData.time_zone, "UTC");
    const requestedSlot = `${input.starts_at},${input.ends_at}`;
    assert.ok(slotData.slots.some((slot) => slot.starts_at === input.starts_at && slot.ends_at === input.ends_at));
    await form.locator('[name="slot"]').selectOption(requestedSlot);
    await form.locator("[name=units]").fill("2");
    assert.equal(await form.locator('[name="slot"]').isDisabled(), true, "changing capacity must invalidate old suggestions");
    await form.locator("[name=units]").fill("1");
    const refreshedSlotsPromise = page.waitForResponse((response) =>
      response.url().endsWith("/__zelyra/calendar/slots") && response.request().method() === "POST",
    );
    await form.getByRole("button", { name: /find available times/i }).click();
    const refreshedSlots = await refreshedSlotsPromise;
    assert.equal(refreshedSlots.status(), 200);
    await form.locator('[name="slot"]').selectOption(requestedSlot);
  }

  const endpoint = input.action === "booking" ? "book" : input.action === "cancellation" ? "cancel" : "reschedule";
  const apiResponsePromise = page.waitForResponse((response) =>
    response.url().endsWith(`/__zelyra/calendar/${endpoint}`) && response.request().method() === "POST",
  );
  await form.getByRole("button", { name: /request booking|confirm cancellation|request time change/i }).click();
  const apiResponse = await apiResponsePromise;
  assert.equal(apiResponse.status(), input.action === "booking" ? 201 : 200);
  const responseBody = await apiResponse.json();
  if (input.action === "booking") {
    assert.ok(Number.isSafeInteger(responseBody.booking_id) && responseBody.booking_id > 0);
    await page.getByText("Booking confirmed.").waitFor();
  } else if (input.action === "cancellation") {
    assert.equal(responseBody.cancelled, true);
    await page.getByText("Booking cancelled.").waitFor();
  } else {
    assert.equal(responseBody.rescheduled, true);
    await page.getByText("Booking time updated.").waitFor();
  }
  assert.ok(requestedUrls.every((url) => !url.includes(input.token)), "bearer tokens must never appear in request URLs");
  assert.ok(apiResponse.request().postData().includes(input.token), "the token should be sent only in the POST body");
  assert.doesNotMatch(await page.locator("body").innerText(), new RegExp(input.token));
  console.log(JSON.stringify(responseBody));
} finally {
  await browser.close();
}
