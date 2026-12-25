const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const { once } = require("node:events");
const { mkdtempSync, rmSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join } = require("node:path");

module.exports = async function workspace(browser, binary) {
  const dir = mkdtempSync(join(tmpdir(), "bis-catalog-"));
  const page = await browser.newPage({ viewport: { width: 375, height: 800 } });
  page.setDefaultTimeout(7500);
  page.on("dialog", dialog => dialog.accept());
  let child;
  async function start() {
    child = spawn(binary, ["--port", "0", "--dashboard", "--config",
      "examples/reporting-stateful.yaml", "--database", join(dir, "bis.sqlite")],
      { stdio: ["ignore", "pipe", "inherit"] });
    const [line] = await once(child.stdout, "data", { signal: AbortSignal.timeout(10000) });
    return line.toString().trim().replace("Listening on ", "");
  }
  async function stop() {
    if (!child || child.exitCode !== null || child.signalCode) return;
    const exited = once(child, "exit");
    child.kill();
    await exited;
  }
  try {
    let origin = await start();
    await page.goto(origin + "/dashboard/designer");
    await page.click("#blank");
    await page.fill("#name", "receipt-demo");
    await page.click("#launch");
    await page.waitForSelector("#detail");
    assert.equal(await page.textContent("#scenario"), "receipt-demo · r1");
    assert.equal((await page.request.get(origin + "/instances/1/example")).status(), 200);
    await stop();
    origin = await start();
    await page.goto(origin + "/dashboard");
    await page.waitForSelector("#entries tr");
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    await page.click("#verification summary");
    await page.click("#add-check");
    await page.fill("#expectations input[name=route]", "/example");
    await page.fill("#expectations input[name=status]", "200");
    await page.fill("#expectations input[name=expr]", '{"lt":[{"get":["entry","status"]},200]}');
    await page.click("#verify");
    await page.waitForSelector("#result:text('Failed')");
    await page.fill("#expectations input[name=expr]", '{"lt":[{"get":["entry","status"]},400]}');
    await page.click("#verify");
    await page.waitForSelector("#result:text('Passed')");
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    await page.fill("#expectations input[name=count]", "2");
    await page.click("#verify");
    await page.waitForSelector("#result:text('missing_request')");
    const exported = page.waitForEvent("download");
    await page.click("#save-checks");
    assert.equal((await exported).suggestedFilename(), "verify.json");
    await page.fill("#filter", "404");
    assert.equal(await page.locator("#entries tr").count(), 0);
    await page.fill("#filter", "example");
    assert.equal(await page.locator("#entries tr").count(), 1);
    for (const id of ["csv", "json"]) {
      const file = page.waitForEvent("download");
      await page.click("#" + id);
      assert.equal((await file).suggestedFilename(), "bis-1-interactions." + id);
    }
    await page.click("#clear");
    await page.waitForSelector("#nohistory");
    await page.click("#verify");
    await page.waitForSelector("#result:text('incomplete')");
    await page.selectOption("#catalog", { index: 1 });
    await page.click("#create");
    await page.waitForSelector("#refresh:enabled");
    assert.equal(await page.textContent("#title"), "Instance #2");
    assert.equal(await page.textContent("#scenario"), "receipt-demo · r1");
    await page.click(".designer-link");
    await page.click("#catalog button:text('Edit')");
    await page.waitForSelector("#workspace");
    assert.equal(await page.inputValue("#name"), "receipt-demo");
    await page.click("#store");
    await page.waitForSelector("#state:text('Saved · r2')");
    await page.click("#library");
    await page.click("#catalog button:text('Duplicate')");
    await page.waitForSelector("#workspace");
    assert.equal(await page.inputValue("#name"), "receipt-demo-copy");
    await page.click("#store");
    await page.waitForSelector("#state:text('Saved · r3')");
    await page.click("#library");
    await page.waitForSelector("#catalog .row:nth-child(2)");
    await page.click("#catalog .row:nth-child(2) button:text('Delete')");
    await page.waitForSelector("#catalog .row:nth-child(2)", { state: "detached" });
    await page.getByText("Receipt retries", { exact: true }).click();
    await page.waitForSelector("#workspace");
    const fault = page.getByRole("combobox", { name: "Fault (omit body)" });
    assert.equal(await fault.inputValue(), "disconnect");
    await fault.selectOption("malformed_json");
    await page.getByLabel("Response delay (ms)", { exact: true }).fill("50");
    await page.click("#validate");
    await page.waitForSelector("#preview[open]");
    const reply = JSON.parse(await page.textContent("#source")).routes[0].rules[0].actions.at(-1).respond;
    assert.deepEqual(reply, { status: 201, fault: "malformed_json", delay_ms: 50 });
    await page.click("#close");
    await page.click("#contract");
    await page.getByText("Disable response validation").click();
    await page.getByText("Enable response validation").waitFor();
    console.log("Verification builder and fault editing verified");
    console.log("Workspace save, run, recovery, exports and catalog verified");
  } finally {
    await stop();
    await page.close();
    rmSync(dir, { recursive: true, force: true });
  }
};
