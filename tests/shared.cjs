const assert = require("node:assert/strict");
const { spawn, execFileSync } = require("node:child_process");
const { once } = require("node:events");
const { mkdtempSync, rmSync, readFileSync, writeFileSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join } = require("node:path");

module.exports = async function shared(browser, binary) {
  const dir = mkdtempSync(join(tmpdir(), "bis-shared-"));
  const file = join(dir, "policy.json");
  const admin = execFileSync(binary, ["--init-shared", file], { encoding: "utf8" }).trim();
  const viewer = JSON.parse(execFileSync(binary, ["--generate-key"], { encoding: "utf8" }));
  const policy = JSON.parse(readFileSync(file, "utf8"));
  policy.users.push({ name: "inspector", role: "viewer", key_sha256: viewer.key_sha256 });
  writeFileSync(file, JSON.stringify(policy));
  const child = spawn(binary, ["--port", "0", "--dashboard", "--config",
    "examples/authentication.yaml", "--shared", file], { stdio: ["ignore", "pipe", "inherit"] });
  const page = await browser.newPage();
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  page.setDefaultTimeout(7500);
  try {
    const [line] = await once(child.stdout, "data", { signal: AbortSignal.timeout(10000) });
    const origin = line.toString().trim().replace("Listening on ", "");
    // Force the fast-session response order. The sign-in dialog may exist before
    // app.js disables dashboard controls while awaiting session readiness.
    await page.route("**/dashboard/app.js", async route => {
      await page.waitForSelector("#simulator-key", { state: "attached" });
      await route.continue();
    });
    await page.goto(origin + "/dashboard");
    assert.equal(await page.isEnabled("#simulator-key"), true);
    assert.equal(await page.isEnabled("#refresh"), false);
    async function login(key) {
      await page.waitForSelector("#simulator-key:enabled");
      await page.fill("#simulator-key", key);
      await page.press("#simulator-key", "Enter");
      await page.waitForSelector("#refresh:enabled");
    }
    await login(admin);
    await page.unroute("**/dashboard/app.js");
    await page.click("#start");
    await page.fill("#readers", "inspector");
    await page.click("#share");
    await page.waitForSelector("#refresh:enabled");
    await page.click("#accounts summary");
    await page.click("#audit");
    await page.waitForSelector("#activity li");
    assert.match(await page.textContent("#activity"), /share/);
    await page.click("#logout");
    await login(viewer.key);
    await page.waitForSelector("#ownership");
    assert.match(await page.textContent("#ownership"), /read only/);
    for (const id of ["create", "delete", "share", "reset", "accounts", "clear"]) {
      assert.equal(await page.isVisible("#" + id), false, id);
    }
    const download = page.waitForEvent("download");
    await page.click("#csv");
    assert.equal((await download).suggestedFilename(), "interactions.csv");
    assert.equal(await page.evaluate(() => localStorage.length + sessionStorage.length), 0);
    assert.deepEqual(errors, []);
  } finally {
    child.kill();
    await page.close();
    rmSync(dir, { recursive: true, force: true });
  }
};
