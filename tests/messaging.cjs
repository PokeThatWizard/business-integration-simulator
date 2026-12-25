const assert = require("node:assert/strict");
const { spawn } = require("node:child_process");
const { once } = require("node:events");

module.exports = async function messaging(browser, binary) {
  const proc = spawn(binary, ["--port", "0", "--dashboard", "--config", "examples/reporting-messaging.yaml"],
    { stdio: ["ignore", "pipe", "inherit"] });
  const page = await browser.newPage();
  const errors = [];
  page.on("pageerror", e => errors.push(e.message));
  page.on("dialog", d => d.accept());
  page.setDefaultTimeout(7500);
  try {
    const [line] = await once(proc.stdout, "data", { signal: AbortSignal.timeout(10000) });
    const origin = line.toString().trim().replace("Listening on ", "");
    await page.goto(origin + "/dashboard");
    await page.click("#create");
    await page.waitForSelector("#messaging");
    assert.equal((await page.request.post(origin + "/instances/1/reports", { data: {} })).status(), 201);
    await page.click("#advance button");
    await page.waitForSelector("#copies details:nth-child(2)");
    await page.selectOption("#queue", "audit");
    await page.click("#message-check button");
    await page.waitForSelector("#queue-result:text('Passed')");
    await page.click("#copies summary");
    await page.click("#copies button:text('Duplicate')");
    await page.waitForSelector("#copies details:nth-child(3)");
    await page.selectOption("#queue", "audit");
    await page.click("#message-check button");
    await page.waitForSelector("#queue-result:text('Failed')");
    await page.click("#copies summary");
    await page.click("#copies button:text('Drop')");
    await page.waitForSelector("#copies details:nth-child(3)", {state: "detached"});
    assert.deepEqual(errors, []);
    console.log("Message inspection, duplication, assertions and drop verified");
  } finally { proc.kill(); await page.close(); }
};
