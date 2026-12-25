"use strict";

const el = id => document.getElementById(id);
const endpoint = "/admin/v1/instances";
let current = null;
let busy = false;
let session;

function node(tag, text) {
  const item = document.createElement(tag);
  item.textContent = text;
  return item;
}

async function request(path, method = "GET", data, base = endpoint) {
  const response = await bisAccess.request(base + path, {
    method, cache: "no-store", mode: "same-origin", signal: AbortSignal.timeout(15000),
    headers: data ? { "Content-Type": "application/json" } : {},
    body: JSON.stringify(data)
  });
  if ([202, 204].includes(response.status)) return;
  const value = await response.json();
  if (!response.ok) throw new Error(response.status + " · " + value.error);
  return value;
}

function options(id, values, previous) {
  const select = el(id);
  select.replaceChildren(...values.map(value => new Option(value, value)));
  if (values.includes(previous)) select.value = previous;
}

function showValue() {
  const records = current.collections[el("collection").value];
  el("value").textContent = records?.[el("key").value] ?? "No records in this collection.";
}

function showKeys(previous) {
  const records = current.collections[el("collection").value];
  options("key", Object.keys(records ?? {}).sort(), previous);
  showValue();
}

function showTargets(previous) {
  const name = current.manual_events[el("event").value];
  const keys = name ? Object.keys(current.collections[name]).sort() : [];
  options("target", keys, previous);
  el("hint").textContent = name
    ? (keys.length ? "Applies to " + name + "." : "No records in " + name + " yet.")
    : "No manual events configured.";
}

function scenarioLabel(summary) {
  return summary.scenario + (summary.revision ? " · r" + summary.revision : "");
}

function showHistory(history) {
  const filter = el("filter").value.trim().toLowerCase();
  const matches = history.filter(e => !filter || [e.method, e.route, e.rule, e.status, e.outcome, e.correlation_id,
    "generation " + e.generation, JSON.stringify(e.warnings)].join(" ").toLowerCase().includes(filter));
  el("nohistory").textContent = filter ? "No matching interactions." : "Send a request to the instance URL, then refresh to see activity.";
  el("retained").textContent = (filter ? matches.length + " of " : "") + history.length + " retained · newest first";
  el("nohistory").hidden = matches.length > 0;
  el("entries").replaceChildren(...matches.reverse().map(entry => {
    const row = node("tr", "");
    const status = node("span", entry.status);
    if (entry.status >= 400) status.className = "bad";
    const cell = node("td", "");
    cell.append(status);
    const outcome = node("td", entry.outcome);
    for (const warning of entry.warnings ?? []) {
      outcome.append(node("p", warning.location + " · " + warning.code));
    }
    const route = [entry.method, entry.route].filter(Boolean).join(" ");
    row.append(node("td", entry.sequence), node("td", entry.generation),
      node("td", route), node("td", entry.rule ?? "—"), cell, outcome);
    return row;
  }));
}

function showSnapshot(snapshot) {
  const { summary, manual_events, collections, history } = snapshot;
  const same = current?.summary.id === summary.id &&
    current.summary.generation === summary.generation;
  const previous = id => same ? el(id).value : undefined;
  if (current?.summary.id !== summary.id) {
    el("expectations").replaceChildren();
    el("cursor").value = 0;
    el("result").textContent = "";
    el("verification").querySelector("details").open = false;
  } else if (current.summary.interactions !== summary.interactions || current.history.length !== history.length) {
    el("result").textContent = "";
  }
  current = snapshot;
  const access = summary.access;
  const readOnly = access && (session.user.role === "viewer" ||
    (session.user.role !== "admin" && session.user.name !== access.owner));
  el("sharing").hidden = !access;
  if (access) {
    el("ownership").textContent = "Owner " + access.owner + " · expires " +
      new Date(access.expires_ms).toLocaleString() + (readOnly ? " · read only" : "");
    el("grants").hidden = readOnly;
    el("readers").value = access.readers.join(", ");
    el("redeliver").hidden = !summary.redeliverable;
    for (const id of ["clear", "reset", "delete"]) el(id).hidden = readOnly;
  }
  el("scenario").textContent = scenarioLabel(summary);
  if (!same) el("filter").value = "";
  for (const format of ["csv", "json"]) {
    el(format).href = endpoint + "/" + summary.id + "/interactions." + format;
  }
  el("title").textContent = "Instance #" + summary.id;
  el("base").textContent = location.origin + summary.base_path;
  const metrics = [["Generation", summary.generation], ["Records", summary.records],
    ["Interactions", summary.interactions]];
  const flow = summary.workflow;
  if (flow) metrics.push([flow.clock === "virtual" ? "Virtual time" : "Elapsed time",
    flow.now_ms + " ms"], ["Pending events", flow.pending]);
  el("metrics").replaceChildren(...metrics.map(([label, value]) => {
    const item = node("div", "");
    item.append(node("dt", label), node("dd", value));
    return item;
  }));
  options("collection", Object.keys(collections).sort(), previous("collection"));
  el("pickers").hidden = !el("collection").length;
  showKeys(previous("key"));
  el("controls").hidden = !flow || readOnly;
  el("advance").hidden = flow?.clock !== "virtual";
  el("trigger").hidden = !Object.keys(manual_events).length;
  options("event", Object.keys(manual_events).sort(), previous("event"));
  showTargets(previous("target"));
  showHistory(history);
  showMessages(snapshot.messages, readOnly);
}

function command(action) {
  return mutate("/messages", "POST", { generation: current.summary.generation, command: action });
}

function showMessages(data, readOnly) {
  el("messaging").hidden = !data;
  if (!data) return;
  const queues = Object.keys(data.queues);
  options("queue", queues, el("queue").value);
  el("queue-result").textContent = "";
  el("topology").textContent = queues.length + " queues · " + data.copies.length +
    " copies · " + data.max_attempts + " attempts per copy · " + data.retry_ms + " ms retry delay";
  el("topology-editor").hidden = !!readOnly;
  el("bindings").textContent = JSON.stringify(data.bindings, null, 2);
  const control = (parent, title, action) => {
    if (readOnly) return;
    const button = node("button", title);
    button.onclick = action;
    parent.append(button);
  };
  el("consumers").replaceChildren(...data.consumers.map(c => {
    const row = node("p", c.queue + " · session " + c.session + " ");
    control(row, "Disconnect", () => {
      if (confirm("Disconnect session " + c.session + " and requeue all its unacknowledged deliveries?"))
        command({ disconnect: { session: c.session } });
    });
    return row;
  }));
  el("copies").replaceChildren(...data.copies.map(m => {
    const item = node("details", "");
    item.append(node("summary", m.queue + " · #" + m.id + " · " + m.state + " · attempt " + m.attempt),
      node("pre", JSON.stringify(m, null, 2)));
    const apply = action => command({ copy: { id: m.id, attempt: m.attempt, action } });
    control(item, "Duplicate", () => apply("duplicate"));
    if (m.attempt < data.max_attempts) control(item, "Redeliver", () => {
      if (!m.session || confirm("Disconnect session " + m.session + " and requeue all its outstanding deliveries?")) apply("redeliver");
    });
    if (!m.session && m.state !== "dead") control(item, "Delay", () => {
      const ms = Number(prompt("Delay in simulation milliseconds", "1000"));
      if (Number.isSafeInteger(ms) && ms > 0) apply({ delay: { ms } });
    });
    if (!m.session) control(item, "Drop", () => {
      if (confirm("Drop copy #" + m.id + "?")) apply("drop");
    });
    return item;
  }));
}

el("topology-form").onsubmit = event => {
  event.preventDefault();
  const op = el("topology-op").value;
  const queue = el("queue-name").value, exchange = el("exchange-name").value;
  const durable = el("durable").checked;
  if (op === "queue") return command({ queue: { name: queue, definition: { durable } } });
  if (op === "exchange") return command({ exchange: { name: exchange, definition: { durable, type: el("exchange-type").value } } });
  command({ [op]: { binding: { exchange, queue, key: el("routing-key").value } } });
};

el("message-check").onsubmit = async event => {
  event.preventDefault();
  const snapshot = current;
  try {
    const result = await request("/" + snapshot.summary.id + "/verify-messages", "POST", {
      generation: snapshot.summary.generation, queue: el("queue").value,
      state: el("queue-state").value, count: el("queue-count").valueAsNumber
    });
    if (current === snapshot) el("queue-result").textContent = (result.passed ? "Passed" : "Failed") + " · observed " + result.actual;
  } catch (error) { message(error.message, true); }
};

function message(text, error = false) {
  el("notice").textContent = text;
  el("notice").classList.toggle("error", error);
}

async function refresh(id) {
  session = await bisAccess.ready;
  const workspace = await request("/admin/v1/workspace", "GET", undefined, "");
  el("mode").textContent = workspace.persistent ? "SQLite workspace" : "In memory · cleared on exit";
  const catalog = await request("/admin/v1/scenarios", "GET", undefined, "");
  const previous = el("catalog").value;
  el("catalog").replaceChildren(new Option(workspace.startup + " · startup", ""),
    ...catalog.map(s => new Option(scenarioLabel(s), JSON.stringify({ scenario: s.name, revision: s.revision }))));
  if ([...el("catalog").options].some(o => o.value === previous)) el("catalog").value = previous;
  const instances = await request("");
  if (session.shared) {
    const { user, users, instances_per_user, requests_per_minute } = session;
    const count = instances.filter(item => item.access.owner === user.name).length;
    el("account").hidden = false;
    el("identity").textContent = user.name + " · " + user.role;
    el("usage").textContent = count + " of " + instances_per_user + " personal instances · " +
      requests_per_minute + " requests per minute";
    document.querySelector(".designer-link").hidden = !["developer", "admin"].includes(user.role);
    el("accounts").hidden = user.role !== "admin";
    el("roster").textContent = users.map(u => u.name + " (" + u.role + ")").join(" · ");
    if (user.role === "viewer") {
      el("create").hidden = el("start").hidden = el("catalog").parentElement.hidden = true;
      el("empty").querySelector("h1").textContent = "No shared instances";
      el("empty").querySelector("p").textContent = "An instance owner can grant you read access.";
    }
  }
  if (id == null) id = instances[0]?.id;
  el("total").textContent = instances.length;
  el("instances").replaceChildren(...instances.map(summary => {
    const button = node("button", "Instance #" + summary.id);
    button.append(node("small", scenarioLabel(summary)));
    if (summary.id === id) button.setAttribute("aria-current", "true");
    button.onclick = () => run(() => summary.id);
    return button;
  }));
  if (id != null) {
    if (!Number.isSafeInteger(id)) throw new Error("Instance ID exceeds browser precision");
    showSnapshot(await request("/" + id + "/snapshot"));
  } else {
    current = null;
  }
  el("empty").hidden = !!current;
  el("detail").hidden = !current;
}

// A failed write may have reached the server. Never retry mutations automatically.
async function run(action) {
  if (busy) return;
  busy = true;
  message("");
  document.querySelectorAll("button, input, select").forEach(item => item.disabled = true);
  try {
    await refresh(await action());
  } catch (error) {
    current = null;
    el("detail").hidden = true;
    el("empty").hidden = true;
    message(error.message + ". Refresh to check the current state.", true);
  } finally {
    busy = false;
    document.querySelectorAll("button, input, select").forEach(item => item.disabled = false);
  }
}

el("logout").onclick = () => location.reload();
el("share").onclick = () => mutate("/access", "PUT",
  { readers: el("readers").value.split(",").map(s => s.trim()).filter(Boolean) });
el("redeliver").onclick = () => mutate("/redeliver", "POST");
el("audit").onclick = async () => {
  try {
    const entries = await request("/admin/v1/audit", "GET", undefined, "");
    el("activity").replaceChildren(...entries.reverse().map(e => node("li",
      [new Date(e.time_ms).toLocaleString(), e.user || "anonymous", e.operation,
        e.instance_id ? "#" + e.instance_id : "", e.status].filter(Boolean).join(" · "))));
  } catch (error) { message(error.message, true); }
};
for (const format of ["csv", "json"]) {
  el(format).onclick = async event => {
    if (!session?.shared) return;
    event.preventDefault();
    try {
      const response = await bisAccess.request(el(format).href);
      if (!response.ok) throw new Error("Export failed (" + response.status + ")");
      const link = node("a", "");
      link.download = "interactions." + format;
      link.href = URL.createObjectURL(await response.blob());
      link.click();
      setTimeout(() => URL.revokeObjectURL(link.href), 30000);
    } catch (error) { message(error.message, true); }
  };
}

el("create").onclick = el("start").onclick = () => run(async () => {
  const selection = el("catalog").value;
  return (await request("", "POST", selection ? JSON.parse(selection) : undefined)).id;
});
el("refresh").onclick = () => run(() => current?.summary.id);
el("collection").onchange = () => showKeys();
el("key").onchange = showValue;
el("event").onchange = () => showTargets();
el("copy").onclick = async () => {
  try {
    await navigator.clipboard.writeText(el("base").textContent);
    message("Instance URL copied.");
  } catch {
    message("Select the instance URL to copy it manually.");
  }
};

function mutate(path, method, data) {
  const id = current.summary.id;
  return run(async () => {
    try {
      await request("/" + id + path, method, data);
    } catch (error) {
      message(error.message + ". Check the refreshed state before trying again.", true);
      return id;
    }
    return method === "DELETE" && !path ? null : id;
  });
}

el("reset").onclick = () => {
  if (confirm("Reset " + el("title").textContent + "? Records and pending events will reset. History stays.")) {
    mutate("/reset", "POST");
  }
};
el("delete").onclick = () => {
  if (confirm("Delete " + el("title").textContent + " and all its history?")) mutate("", "DELETE");
};
el("advance").onsubmit = event => {
  event.preventDefault();
  mutate("/controls", "POST", { advance_ms: el("milliseconds").valueAsNumber });
};
el("trigger").onsubmit = event => {
  event.preventDefault();
  mutate("/controls", "POST", { trigger: el("event").value, key: el("target").value });
};
el("filter").oninput = () => showHistory(current.history);
el("clear").onclick = () => {
  if (confirm("Clear all retained interactions for " + el("title").textContent + "?")) mutate("/interactions", "DELETE");
};
const checks = el("expectations");
function invalidate() { el("result").textContent = ""; }
el("verification").oninput = invalidate;
el("mark").onclick = () => {
  el("cursor").value = current.summary.interactions;
  invalidate();
};
el("add-check").onclick = () => {
  if (checks.children.length >= 128) return message("A plan supports up to 128 rows.", true);
  const row = node("div", "");
  row.className = "expectation";
  for (const [key, title, min, max] of [
    ["method", "Method"], ["route", "Route"], ["rule", "Rule"], ["status", "Status", 100, 599],
    ["outcome", "Outcome"], ["generation", "Gen.", 0, Number.MAX_SAFE_INTEGER], ["count", "Count", 1, 1024]
  ]) {
    const label = node("label", title);
    const input = document.createElement("input");
    input.name = key;
    input.placeholder = "Any";
    if (min !== undefined) Object.assign(input, { type: "number", min, max });
    if (key === "count") Object.assign(input, { value: "1", required: true });
    if (key === "method") Object.assign(input, { value: "GET", required: true, maxLength: 32 });
    label.append(input);
    row.append(label);
  }
  const remove = node("button", "Remove");
  remove.onclick = () => { row.remove(); invalidate(); };
  row.append(remove);
  const expr = node("label", "Expression (optional JSON)");
  expr.style.gridColumn = "1 / -1";
  const editor = document.createElement("input");
  editor.name = "expr";
  editor.placeholder = '{"lt":[{"get":["entry","status"]},400]}';
  editor.oninput = () => {
    editor.setCustomValidity("");
    if (editor.value) {
      try { parseExpression(editor.value); }
      catch { editor.setCustomValidity("Enter a JSON expression or clear the field."); }
    }
  };
  expr.append(editor);
  row.append(expr);
  checks.append(row);
  invalidate();
};

function parseExpression(source) {
  return JSON.parse(source, (key, value, context) =>
    typeof value === "number" ? JSON.rawJSON(context.source) : value);
}
function plan() {
  const expectations = Array.from(checks.children, row => {
    const fields = {};
    for (const input of row.querySelectorAll("input")) {
      if (!input.value) continue;
      if (input.name === "expr") fields.expr = parseExpression(input.value);
      else fields[input.name] = input.type === "number" ? input.valueAsNumber : input.value;
    }
    return fields;
  });
  return { after_sequence: el("cursor").valueAsNumber, expectations };
}

function validPlan() {
  return Array.from(el("verification").querySelectorAll("input")).every(input => input.reportValidity());
}
el("save-checks").onclick = () => {
  if (!validPlan()) return;
  const link = node("a", "");
  link.href = URL.createObjectURL(new Blob([JSON.stringify(plan(), null, 2)], { type: "application/json" }));
  link.download = "verify.json";
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 30000);
};
el("verify").onclick = async () => {
  if (busy || !validPlan()) return;
  busy = true;
  const result = el("result");
  const id = current.summary.id;
  const body = plan();
  document.querySelectorAll("button, input, select").forEach(item => item.disabled = true);
  try {
    const report = await request("/" + id + "/verify", "POST", body);
    result.classList.toggle("bad", !report.passed);
    const summary = report.matched + " matched through sequence " + report.through_sequence;
    const where = report.expectation ? "Row " + report.expectation + " · occurrence " + report.occurrence : "Extra request";
    result.textContent = report.passed ? "Passed · " + summary :
      "Failed · " + where + " · " + report.reason + " · " + summary +
      (report.actual ? "\n" + JSON.stringify(report.actual, null, 2) : "");
  } catch (error) {
    result.classList.add("bad");
    result.textContent = error.message.includes("history_incomplete") ?
      "History is incomplete or the cursor is ahead. Refresh and choose a retained starting point." : error.message;
  } finally {
    busy = false;
    document.querySelectorAll("button, input, select").forEach(item => item.disabled = false);
  }
};
run(() => Number(new URLSearchParams(location.search).get("instance")) || null);
