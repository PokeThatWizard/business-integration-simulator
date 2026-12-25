const assert = require("node:assert/strict");
const { mkdtemp, readFile, rm } = require("node:fs/promises");
const { tmpdir } = require("node:os");
const { join } = require("node:path");
const { spawn } = require("node:child_process");
const { once } = require("node:events");

async function replay(page, binary, file) {
  const child = spawn(binary, ["--port", "0", "--config", file],
    { stdio: ["ignore", "pipe", "inherit"] });
  try {
    const [line] = await once(child.stdout, "data", { signal: AbortSignal.timeout(10000) });
    const origin = line.toString().trim().replace("Listening on ", "");
    assert.match(origin, /^http:\/\/127\.0\.0\.1:\d+$/);
    const post = async (path, data, status) => {
      const result = await page.request.post(origin + path, { data });
      assert.equal(result.status(), status, path);
      return result.json();
    };
    const admin = "/admin/v1/instances";
    const control = admin + "/1/controls";
    assert.equal((await post(admin, {}, 201)).scenario, "receipt-demo");
    for (const suffix of ["", "?outcome=reject", "?outcome=hold"]) {
      await post("/instances/1/reports" + suffix, { trade: "synthetic" }, 201);
    }
    const batch = async () => (await page.request.get(origin + "/instances/1/reports")).json();
    await post(control, { advance_ms: 5000 }, 200);
    assert.equal((await batch())["3"].technical, "PENDING");
    assert.equal((await batch())["1"].technical, "ACCEPTED");
    await post(control, { advance_ms: 10000 }, 200);
    assert.deepEqual(Object.values(await batch()).map(r => r.validation), ["ACCEPTED","REJECTED","PENDING"]);
    await post(control, { trigger: "accept", key: "3" }, 200);
    assert.equal((await batch())["3"].validation, "ACCEPTED");
  } finally { child.kill(); }
}

module.exports = async function designer(browser, origin, binary) {
  const page = await browser.newPage({ viewport: { width: 1360, height: 900 } });
  page.setDefaultTimeout(7500);
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  page.on("dialog", dialog => dialog.accept());
  const click = selector => page.click(selector);
  const button = name => page.getByRole("button", { name, exact: true }).click();
  const field = name => page.getByLabel(name, { exact: true });
  const dir = await mkdtemp(join(tmpdir(), "bis-designer-"));
  const file = join(dir, "scenario.json");
  const save = async selector => {
    const [item] = await Promise.all([page.waitForEvent("download"), click(selector)]);
    await item.saveAs(file);
    return readFile(file, "utf8");
  };
  const upload = async (selector, source) => {
    const [chooser] = await Promise.all([page.waitForEvent("filechooser"), click(selector)]);
    await chooser.setFiles(source);
  };
  try {
    await page.goto(origin + "/dashboard");
    await click(".designer-link");
    await page.waitForSelector("#templates button");
    await page.getByText("Decode a reference", { exact: true }).click();
    await click("#transforms");
    assert.match(await page.innerText("#panel"), /fixed_reference@1/);
    assert.doesNotMatch(await page.innerText("#panel"), /fixed_reference@2/);
    await page.locator("#panel textarea").fill('{"decode":"fixed_reference@1","other":"fixed_reference@1"}');
    await click("#validate");
    await page.waitForSelector("#preview[open]");
    assert.equal(await page.innerText("#command"), "bis --config reporting-references.json --port 8081 --allow-transform fixed_reference@1 --dashboard");
    assert.equal(JSON.parse(await save("#download")).transforms.other, "fixed_reference@1");
    await click("#library");
    assert.equal(await page.locator("#templates button").count(), 11);
    await upload("#open", "examples/reporting-fees.yaml");
    await click("#transforms");
    assert.match(await page.innerText("#panel"), /fees@1:[a-f0-9]{64}/);
    assert.match(await page.innerText("#panel"), /"amount":"decimal"/);
    await click("#validate");
    await page.waitForSelector("#preview[open]");
    assert.equal(await page.innerText("#command"), "bis --config reporting-fees.json --port 8081 --script fees-v1.bis --dashboard");
    const fees = JSON.parse(await save("#download"));
    assert.match(fees.transforms.pricing, /^fees@1:[a-f0-9]{64}$/);
    await click("#library");
    if (process.env.BIS_DESIGN) await page.screenshot({path: process.env.BIS_DESIGN + "-start.png"});
    await page.getByText("Data-driven reporting", { exact: true }).click();
    await page.waitForSelector("#panel textarea");
    const rules = JSON.parse(await save("#export"));
    assert.equal(rules.schema_version, 5);
    assert.deepEqual(rules.routes[0].rules[0].when.expr.ne[0].unique[0].find[1], ["external"]);
    assert.equal(rules.workflow.events.validate.set.reason.$expr.if[2], "PARTY_COUNT_MISMATCH");
    await click("#library");
    await page.getByText("Reporting with messaging", { exact: true }).click();
    await click("#workflow");
    await button("technical");
    await page.waitForSelector("#panel textarea");
    const exported = JSON.parse(await save("#export"));
    assert.equal(exported.messaging.handlers.length, 2);
    assert.equal(exported.workflow.events.technical.publish.exchange, "receipts");
    await click("#library");
    await page.getByText("Regulatory reporting", { exact: true }).click();
    await page.fill("#name", "receipt-demo");
    await button("hold");
    await field("Delay (ms)").fill("7000");
    await click("#workflow");
    assert.match(await page.textContent("#panel"), /7000 ms/);
    await button("technical");
    await page.getByLabel("Fields to update").fill('{"technical":"ACCEPTED","checked":true}');
    if (process.env.BIS_DESIGN) await page.screenshot({path: process.env.BIS_DESIGN + "-events.png"});
    await click("#validate");
    await page.waitForSelector("#preview[open]");
    assert.match(await page.textContent("#source"), /7000/);
    const document = JSON.parse(await save("#download"));
    assert.equal(document.workflow.events.technical.set.checked, true);
    await replay(page, binary, file);
    await click("#library");
    await upload("#open", file);
    await page.waitForSelector("#workspace:visible");
    assert.equal(await page.inputValue("#name"), "receipt-demo");
    await click("#library");
    await upload("#open", { name:"bad.yaml", mimeType:"text/plain",
      buffer: Buffer.from(JSON.stringify({ ...document, unexpected: true })) });
    await page.waitForSelector("#notice.error");
    assert.match(await page.textContent("#notice"), /unknown field/);
    await click("#resume");
    assert.equal(await page.inputValue("#name"), "receipt-demo");
    await click("#library");
    await upload("#openapi", "examples/reporting.openapi.yaml");
    await click("#contract");
    const imported = JSON.parse(await save("#export"));
    assert.equal(imported.contract.openapi, "3.0.4");
    await click("#library");
    await upload("#open", { name:"numbers.yaml", mimeType:"text/plain",
      buffer: Buffer.from('schema_version: 1\nname: numbers\nroutes: [{method: GET, path: /n, rules: [{name: a, actions: [{respond: {status: 200, json: [1.0, 9007199254740993, null]}}]}]}]') });
    await field("Path").fill("/numbers");
    assert.match(await save("#export"), /"json":\[1\.0,9007199254740993,null\]/);
    await click("#library");
    await click("#blank");
    await field("Path").fill("/status");
    await field("HTTP status").fill("204");
    await click("#validate");
    await page.waitForSelector("#notice.error");
    assert.match(await page.textContent("#notice"), /forbids a body/);
    await page.getByLabel("Body · JSON").fill("");
    await page.setViewportSize({ width: 375, height: 800 });
    assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
    assert.deepEqual(JSON.parse(await save("#export")).routes[0].rules[0].actions, [{respond:{status:204}}]);
    await page.setViewportSize({ width: 1360, height: 900 });
    await click("#library");
    await page.selectOption("#schema", "3");
    await click("#blank");
    await page.getByRole("combobox", { name: "Method" }).selectOption("POST");
    await field("Path").fill("/jobs");
    await button("＋ Query");
    await page.getByLabel("Query · JSON").fill('{"mode":"slow"}');
    await button("＋ schedule");
    await button("＋ store");
    await button("↑ Earlier");
    await page.getByLabel("Record value").fill('{"state":"pending","state":"lost"}');
    await click("#export");
    await page.waitForSelector("#notice.error");
    assert.match(await page.textContent("#notice"), /duplicate mapping key/);
    await page.getByLabel("Record value").fill('{"state":"pending"}');
    await button("＋ Add fallback");
    await click("#workflow");
    await page.getByLabel("Allow manual trigger").check();
    await page.getByRole("combobox", { name: "Clock" }).selectOption("real");
    const fresh = JSON.parse(await save("#export"));
    assert.deepEqual(fresh.routes[0].rules[0].actions.map(a => Object.keys(a)[0]), ["store","schedule","respond"]);
    assert.equal(fresh.workflow.events.finish.manual, true);
    assert.equal(fresh.workflow.clock, "real");
    assert.equal(fresh.routes[0].fallback.status, 404);
    assert.equal(fresh.routes[0].rules[0].when.query.mode, "slow");
    assert.deepEqual(errors, []);
    console.log("Designer import, editing, export and workflow replay verified");
  } finally {
    await page.close();
    await rm(dir, { recursive: true, force: true });
  }
};
