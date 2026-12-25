// Run from the unpacked distribution with playwright-core and installed Chrome or Edge.
const { chromium } = require("playwright-core");
const { spawn } = require("node:child_process");
const { once } = require("node:events");
const { resolve } = require("node:path");
const assert = require("node:assert/strict");

async function verify(browser, origin) {
  const page = await browser.newPage({ viewport: { width: 1360, height: 900 } });
  page.setDefaultTimeout(7500);
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  page.on("dialog", dialog => dialog.accept());
  const text = selector => page.textContent(selector);
  const click = async selector => {
    await page.click(selector);
    await page.waitForSelector("#refresh:enabled");
  };
  const api = async (path, method = "GET", data, status = 200) => {
    const response = await page.request.fetch(origin + path, { method, data });
    assert.equal(response.status(), status, path);
    if (status !== 204) return response.json();
  };
  const admin = "/admin/v1/instances";
  await page.goto(origin + "/dashboard");
  await click("#start");
  assert.equal(await text("#title"), "Instance #1");
  const payload = { trade: "<img src=x onerror=alert(1)>", parties: 2 };
  await api("/instances/1/reports?outcome=hold", "POST", payload, 201);
  await click("#refresh");
  assert.equal(await page.locator("img").count(), 0);
  assert.deepEqual(JSON.parse(await text("#value")).trade, payload);
  assert.match(await text("#entries"), /header.x-client/);
  assert.equal(await text("#event"), "accept");
  await click("#trigger button");
  assert.match(await text("#notice"), /409/);
  assert.equal(JSON.parse(await text("#value")).validation, "PENDING");
  await click("#advance button");
  assert.equal(JSON.parse(await text("#value")).technical, "ACCEPTED");
  await click("#trigger button");
  const view = JSON.parse(await text("#value"));
  assert.equal(view.validation, "ACCEPTED");
  assert.deepEqual((await api("/instances/1/reports/1")).report, view);

  await api(admin, "POST", {}, 201);
  await api("/instances/2/reports?outcome=hold", "POST", payload, 201);
  for (const data of [{ advance_ms: 5000 }, { trigger: "accept", key: "1" }]) {
    await api(admin + "/2/controls", "POST", data);
  }
  assert.deepEqual((await api("/instances/2/reports/1")).report, view);
  await click("#refresh");
  if (process.env.BIS_SCREENSHOT) await page.screenshot({path: process.env.BIS_SCREENSHOT});
  await page.setViewportSize({ width: 375, height: 800 });
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  await click("#reset");
  assert.match(await text("#value"), /No records/);
  assert.match(await text("#entries"), /header.x-client/);
  assert.equal((await api(admin + "/2")).records, 1);
  await click("#delete");
  assert.equal(await text("#title"), "Instance #2");
  await api(admin + "/2", "DELETE", undefined, 204);
  await click("#refresh");
  assert.match(await text("#notice"), /instance_not_found/);
  assert.equal(await page.isVisible("#detail"), false);
  await click("#refresh");
  await click("#create");
  assert.equal(await text("#title"), "Instance #3");
  assert.deepEqual(errors, []);
}

async function main() {
  const binary = process.argv[2] || (process.platform === "win32" ? "bis.exe" : "bis");
  const server = spawn(resolve(binary), ["--port", "0", "--dashboard", "--allow-transform", "fixed_reference@1", "--script", "examples/fees-v1.bis", "--config",
    "examples/reporting-workflow.yaml", "--openapi", "examples/reporting.openapi.yaml"],
    { stdio: ["ignore", "pipe", "inherit"] });
  let browser;
  try {
    const [line] = await once(server.stdout, "data", { signal: AbortSignal.timeout(10000) });
    const origin = line.toString().trim().replace("Listening on ", "");
    assert.match(origin, /^http:\/\/127\.0\.0\.1:\d+$/);
    browser = await chromium.launch({ channel: process.platform === "win32" ? "msedge" : "chrome" });
    await verify(browser, origin);
    await require("./messaging.cjs")(browser, resolve(binary));
    await require("./designer.cjs")(browser, origin, resolve(binary));
    await require("./workspace.cjs")(browser, resolve(binary));
    await require("./shared.cjs")(browser, resolve(binary));
    console.log("Dashboard and API parity verified");
  } finally {
    server.kill();
    await browser?.close();
  }
}
main().catch(error => { console.error(error); process.exitCode = 1; });
