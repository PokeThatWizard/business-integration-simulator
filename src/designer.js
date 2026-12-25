"use strict";

const el = id => document.getElementById(id);
const limit = 1024 * 1024;
const templates = [
  ["rules", "Business rules", "Data-driven reporting", "Calculate trade amounts, reject mismatched party counts and replay retries."],
  ["messaging", "AMQP", "Reporting with messaging", "Submit and receive reports over HTTP and message queues."],
  ["reporting", "Workflow", "Regulatory reporting", "Submit reports, poll receipts and release held validations."],
  ["static", "Static", "REST responses", "Match a request by header, query or exact JSON."],
  ["stateful", "Stateful", "Store and retrieve", "Generate references and query isolated records."],
  ["async", "Workflow", "Asynchronous jobs", "Submit a job and schedule its completion."],
  ["outage", "Static", "Service outage", "Use a header to switch between success and HTTP 503."],
  ["resilience", "Resilience", "Receipt retries", "Lose an acknowledgement, delay a retry and recover from a broken receipt."],
  ["authentication", "Access", "Mock authentication", "Issue a synthetic bearer token, expire it and refresh access to reporting."],
  ["webhook", "Workflow", "Local webhook", "Trigger a callback to a trusted loopback receiver."]
];
let draft, routeIndex = 0, ruleIndex = 0, section = "routes", eventName;
let saved, persistent, project;
let approved = [];
let dirty = false, download, openapi = false;

function tag(name, text = "", style = "") {
  const item = document.createElement(name);
  item.textContent = text;
  if (style) item.className = style;
  return item;
}

function group(style, ...children) {
  const row = tag("div", "", style);
  row.append(...children);
  return row;
}

function button(label, action, style) {
  const b = tag("button", label, style);
  b.onclick = action;
  return b;
}

function notice(text = "", error = false) {
  el("notice").textContent = text;
  el("notice").classList.toggle("error", error);
  if (text) window.scrollTo(0, 0);
}

function edit() {
  dirty = true;
  el("state").textContent = "Unsaved edits";
  notice();
}

function change(action) {
  action();
  edit();
  render();
}

// Never pass a payload number through Number -> String. Even 1.0 and 1
// may select different rules. Preserve edits as source until Rust validates.
class Fragment {
  constructor(text, label) { this.text = text; this.label = label; }
}

function parse(text) {
  return JSON.parse(text, (_, value, context) => {
    if (typeof value !== "number") return value;
    if (!context?.source || !JSON.rawJSON) throw new Error("Use a current browser with JSON source support.");
    return new Fragment(context.source, "Number");
  });
}

function encode(item) {
  if (item instanceof Fragment) {
    try { JSON.parse(item.text); }
    catch { throw new Error(item.label + " needs a complete JSON value."); }
    return item.text;
  }
  if (Array.isArray(item)) return "[" + item.map(encode).join(",") + "]";
  if (item === null || typeof item !== "object") return JSON.stringify(item);
  return "{" + Object.entries(item).map(([key, value]) => JSON.stringify(key) + ":" + encode(value)).join(",") + "}";
}

function formatted(item) {
  if (item instanceof Fragment) return item.text;
  return JSON.stringify(item, (_, value) => value instanceof Fragment ? JSON.rawJSON(value.text) : value, 2);
}

async function operation(task) {
  document.body.inert = true;
  try { await task(); }
  catch (error) { notice(error.message, true); }
  finally { document.body.inert = false; }
}

async function api(path, body, method = body === undefined ? "GET" : "POST") {
  if (typeof body === "string" && new TextEncoder().encode(body).length > limit) {
    throw new Error("Document exceeds 1 MiB.");
  }
  const response = await bisAccess.request(path.startsWith("/") ? path : "/admin/v1/designer/" + path, {
    method, body,
    mode: "same-origin", cache: "no-store", signal: AbortSignal.timeout(20000)
  });
  if (response.status === 204) return;
  if (response.ok && path === "project-export") return response.blob();
  const result = await response.json();
  if (!response.ok) throw new Error(result.message || result.error);
  return result;
}

function library(show) {
  el("home").hidden = !show;
  el("workspace").hidden = show;
  el("resume").hidden = !draft;
  for (const id of ["export", "export-project", "validate"]) el(id).hidden = show;
  el("library").hidden = show;
  notice();
}

function install(doc, unsaved = false) {
  if (dirty && !confirm("Replace your unsaved scenario?")) return;
  const next = parse(doc.document);
  next.schema_version = Number(next.schema_version.text);
  saved = doc.revision ? { name: next.name, revision: doc.revision } : undefined;
  project = doc.project;
  draft = next;
  routeIndex = ruleIndex = 0;
  section = "routes";
  eventName = undefined;
  dirty = unsaved;
  el("name").value = draft.name;
  el("state").textContent = saved ? "Saved · r" + saved.revision : unsaved ? "New draft" : "Validated";
  library(false);
  render();
  notice(doc.warnings.join("\n"));
}

function save() {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(new Blob([download], { type: "application/json" }));
  link.download = draft.name + ".json";
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 30000);
  dirty = false;
  el("state").textContent = "Export requested";
  el("preview").close();
  notice((el("command").textContent.includes(" --script ") ? "Copy the approved scripts separately using the filenames below. " : "") + "From the download directory run " + el("command").textContent);
}

async function validate(exportNow) {
  const result = await api("validate", encode(draft));
  download = result.document;
  notice(result.warnings.join("\n"));
  el("state").textContent = dirty ? "Validated · unsaved" : "Validated";
  el("source").textContent = formatted(parse(download));
  const ids = new Set(Object.values(JSON.parse(download).transforms ?? {}));
  const flags = [...ids].sort().map(id => id.includes(":")
    ? " --script " + scriptFile(id) : " --allow-transform " + id).join("");
  el("command").textContent = "bis --config " + draft.name + ".json --port 8081" + flags + (draft.schema_version > 1 ? " --dashboard" : "");
  if (exportNow && !result.warnings.length) return save();
  el("warnings").textContent = [...result.warnings, ...(flags.includes(" --script ") ? ["Copy each approved script separately with the filename shown in the command."] : [])].join("\n") || "No validation warnings.";
  el("preview").showModal();
}

function newRule() {
  return { name: "default", actions: [{ respond: { status: 200, json: { ok: true } } }] };
}

function newRoute() {
  return { method: "GET", path: "/example", rules: [newRule()] };
}

function blank() {
  const schema = Number(el("schema").value);
  const doc = { schema_version: schema, name: "my-scenario", routes: [newRoute()] };
  if (schema > 1) doc.initial_data = { items: {} };
  if (schema >= 3) doc.workflow = { clock: "virtual", events: { finish: { collection: "items", set: { done: true } } } };
  install({ document: JSON.stringify(doc), warnings: [] }, true);
}

function field(object, key, title, type = "text", optional = false) {
  const label = tag("label", title);
  const select = Array.isArray(type);
  const input = tag(select ? "select" : type === "json" ? "textarea" : "input");
  if (select) for (const choice of type) input.add(new Option(choice, choice));
  const value = object[key];
  if (type === "json") {
    label.className = "wide";
    input.rows = 3;
    input.spellcheck = false;
  }
  if (value !== undefined) input.value = type === "json" ? formatted(value) :
    value instanceof Fragment ? value.text : value;
  if (optional) input.placeholder = "Omit";
  input.oninput = () => {
    if (optional && input.value === "") delete object[key];
    else if (type === "integer" || type === "json") object[key] = new Fragment(input.value, title);
    else object[key] = input.value;
    edit();
    if (key === "method" || key === "path") routeList();
    if (key === "name") el("rules").children[ruleIndex].textContent = input.value || "Unnamed";
  };
  label.append(input);
  return label;
}

function jsonField(object, key, title, optional = false) {
  return field(object, key, title + " · JSON" + (optional ? " (optional)" : ""), "json", optional);
}

function remove(items, index, select) {
  if (!confirm("Remove this item from the draft?")) return;
  change(() => {
    items.splice(index, 1);
    select(Math.min(index, items.length - 1));
  });
}

function tools(items, index, select, fixedLast = false) {
  const bar = group("tools");
  for (const [offset, label] of [[-1, "↑ Earlier"], [1, "↓ Later"]]) {
    const target = index + offset;
    if (target >= 0 && target < items.length - Number(fixedLast)) bar.append(button(label, () => change(() => {
      [items[index], items[target]] = [items[target], items[index]];
      select(target);
    })));
  }
  if (items.length > 1) bar.append(button("Remove", () => remove(items, index, select), "danger"));
  return bar;
}

function routeList() {
  const buttons = draft.routes.map((route, index) => {
    const item = button("", () => {
      section = "routes";
      routeIndex = index;
      ruleIndex = 0;
      render();
    });
    item.append(tag("span", route.method, "tag " + route.method), tag("span", route.path));
    if (section === "routes" && routeIndex === index) item.setAttribute("aria-current", "true");
    return item;
  });
  el("routes").replaceChildren(...buttons);
}

function responseFields(response) {
  return group("fields", field(response, "status", "HTTP status", "integer"),
    field(response, "delay_ms", "Response delay (ms)", "integer", true),
    field(response, "fault", "Fault (omit body)", ["", "disconnect", "malformed_json"], true),
    jsonField(response, "json", "Body", true));
}

function firstCollection() {
  const data = draft.initial_data ?? {};
  try {
    return Object.keys(data instanceof Fragment ? JSON.parse(data.text) : data)[0] ?? "";
  } catch { return ""; }
}

function actionsPanel(actions) {
  const box = group("divider", tag("h3", "Ordered actions"));
  const collection = firstCollection();
  const event = Object.keys(draft.workflow?.events ?? {})[0] ?? "";
  const presets = {
    generate_id: { as: "id" }, store: { collection, key: "sample", value: {} },
    retrieve: { collection, key: "sample", as: "item" }, list: { collection, as: "all" },
    schedule: { event, key: "sample", after_ms: 1000 }
  };
  if (draft.schema_version === 5) presets.derive = { as: "amount", expr: { mul: ["0.1", "3"] } };
  if (draft.messaging) presets.publish = { exchange: "receipts", json: {} };
  actions.forEach((action, index) => {
    const [[name, data]] = Object.entries(action);
    const heading = group("row", tag("h3", (index + 1) + " · " + name));
    if (name !== "respond") {
      heading.append(tools(actions, index, () => {}, true));
    }
    const fields = name === "respond" ? responseFields(data) : group("fields");
    for (const [key, title] of [["collection", "Collection"], ["event", "Event"], ["key", "Record key"],
      ["as", "Variable name"], ["after_ms", "Delay (ms)"]]) {
      if (Object.hasOwn(data, key)) fields.append(field(data, key, title, key === "after_ms" ? "integer" : "text"));
    }
    if (name === "publish") fields.append(field(data, "exchange", "Exchange"), field(data, "correlation_id", "Correlation ID", "text", true), jsonField(data, "json", "Message"));
    if (name === "derive") fields.append(jsonField(data, "expr", "Expression"));
    if (name === "store") fields.append(jsonField(data, "value", "Record value"));
    box.append(group("block", heading, fields));
  });
  if (draft.schema_version > 1 && actions.length < 16) {
    const choices = group("tools");
    for (const [type, data] of Object.entries(presets)) {
      if (draft.schema_version < 3 && ["list", "schedule"].includes(type)) continue;
      choices.append(button("＋ " + type, () => change(() => actions.splice(-1, 0, { [type]: data }))));
    }
    box.append(choices, tag("p", "Use whole references such as ${vars.id}, ${request.body} or ${request.path.id}. Quote them within JSON.", "note"));
  }
  return box;
}

function conditions(rule) {
  const box = group("divider", tag("h3", "Match conditions"));
  const labels = { headers: "Headers", query: "Query", json: "Exact body" };
  if (draft.schema_version > 1) labels.path = "Path parameters";
  if (draft.schema_version >= 3) Object.assign(labels, { record: "Stored field", request_number: "Request number" });
  if (draft.schema_version === 5) labels.expr = "Boolean expression";
  if (!rule.when) box.append(tag("p", "Any request on this endpoint can match.", "note"));
  const add = group("tools");
  for (const [key, title] of Object.entries(labels)) {
    if (!Object.hasOwn(rule.when ?? {}, key)) {
      add.append(button("＋ " + title, () => change(() => {
        rule.when ??= {};
        const defaults = { expr: { exists: ["body", "trade_id"] }, path: { id: "1" }, headers: { "X-Test": "example" }, query: { mode: "test" }, json: {},
          request_number: 1, record: { collection: "", key: "sample", field: "state", equals: "ready" } };
        rule.when[key] = defaults[key];
      })));
      continue;
    }
    const fields = group("fields");
    if (key === "record") {
      const match = rule.when.record;
      fields.append(field(match, "collection", "Collection"), field(match, "key", "Record key"),
        field(match, "field", "Field name"), jsonField(match, "equals", "Expected value"));
    } else if (key === "request_number") fields.append(field(rule.when, key, title, "integer"));
    else fields.append(jsonField(rule.when, key, title));
    const drop = button("Remove condition", () => change(() => {
      delete rule.when[key];
      if (!Object.keys(rule.when).length) delete rule.when;
    }));
    box.append(group("block", fields, group("tools", drop)));
  }
  box.append(add);
  return box;
}

function routePanel(panel) {
  const route = draft.routes[routeIndex];
  const rules = route.rules;
  const rule = rules[ruleIndex];
  panel.append(group("row", tag("h2", "Endpoint"),
    tools(draft.routes, routeIndex, index => { routeIndex = index; ruleIndex = 0; })),
    group("fields", field(route, "method", "Method", ["GET","POST","PUT","PATCH","DELETE"]),
      field(route, "path", "Path")));
  const add = button("＋ Add rule", () => change(() => {
    const next = newRule();
    next.name = "rule-" + (rules.length + 1);
    ruleIndex = rules.push(next) - 1;
  }));
  add.disabled = rules.length >= 128;
  const tabs = group("tabs");
  tabs.id = "rules";
  rules.forEach((entry, index) => {
    const tab = button(entry.name || "Unnamed", () => { ruleIndex = index; render(); });
    if (index === ruleIndex) tab.setAttribute("aria-current", "true");
    tabs.append(tab);
  });
  const control = group("row", tag("h3", "Rules"), add);
  panel.append(group("divider", control, tag("p", "Highest priority wins. Ties follow the order shown.", "note"), tabs),
    group("row", tag("h3", "Rule " + (ruleIndex + 1)), tools(rules, ruleIndex, i => ruleIndex = i)),
    group("fields", field(rule, "name", "Rule name"), field(rule, "priority", "Priority", "integer", true)),
    conditions(rule), actionsPanel(rule.actions));
  const toggle = button(route.fallback ? "Remove fallback" : "＋ Add fallback", () => change(() => {
    if (route.fallback) delete route.fallback;
    else route.fallback = { status: 404 };
  }));
  panel.append(group("divider", group("row", tag("h3", "Fallback response"), toggle)));
  if (route.fallback) panel.append(responseFields(route.fallback));
}

function diagram(events) {
  const map = group("block", tag("h3", "Event connections"));
  let count = 0;
  function link(from, trigger, name) {
    if (count++ >= 128) return;
    const event = Object.hasOwn(events, name) ? events[name] : null;
    const target = event ? event.collection + (event.webhook ? " → webhook" : "") : "Unknown event";
    map.append(group("flow", tag("span", from), tag("b", "→ " + trigger + " →"),
      tag("span", name), tag("b", "→"), tag("span", target)));
  }
  for (const route of draft.routes) for (const rule of route.rules) for (const action of rule.actions) {
    if (action.schedule) link(route.method + " " + route.path + " · " + rule.name,
      formatted(action.schedule.after_ms) + " ms", action.schedule.event);
  }
  for (const [name, event] of Object.entries(events)) if (event.manual) link("Dashboard", "manual", name);
  if (!count) map.append(tag("p", "Add a schedule action or enable a manual event."));
  if (count > 128) map.append(tag("p", "Showing the first 128 connections."));
  return map;
}

function workflowPanel(panel) {
  if (draft.schema_version >= 4) panel.append(tag("h2", "Messaging"), jsonField(draft, "messaging", "Exchanges, queues, bindings and handlers", draft.schema_version === 5));
  const events = draft.workflow.events;
  const names = Object.keys(events).sort();
  if (eventName === undefined || !Object.hasOwn(events, eventName)) eventName = names[0];
  const event = events[eventName];
  const add = button("＋ Add event", () => change(() => {
    let n = 1;
    while (Object.hasOwn(events, "event-" + n)) n++;
    eventName = "event-" + n;
    events[eventName] = { collection: firstCollection(), set: { done: true } };
  }));
  add.disabled = names.length >= 128;
  panel.append(group("row", tag("h2", "Workflow"), add),
    group("fields", field(draft.workflow, "clock", "Clock", ["virtual", "real"])), diagram(events));
  const tabs = group("tabs");
  for (const name of names) {
    const tab = button(name, () => { eventName = name; render(); });
    if (name === eventName) tab.setAttribute("aria-current", "true");
    tabs.append(tab);
  }
  const rename = button("Rename", () => {
    const next = prompt("New event name. Scheduled references will also change.", eventName);
    if (next === null || next === eventName) return;
    if (!/^[\w-]{1,64}$/.test(next) || Object.hasOwn(events, next)) {
      return notice("Choose a unique event name with 1–64 letters, digits, hyphens or underscores.", true);
    }
    change(() => {
      Object.defineProperty(events, next, { value: event, enumerable: true, configurable: true, writable: true });
      delete events[eventName];
      for (const route of draft.routes) for (const rule of route.rules) for (const action of rule.actions) {
        if (action.schedule?.event === eventName) action.schedule.event = next;
      }
      for (const handler of draft.messaging?.handlers ?? []) for (const action of handler.actions) {
        if (action.schedule?.event === eventName) action.schedule.event = next;
      }
      eventName = next;
    });
  });
  const controls = group("tools", rename);
  if (names.length > 1) controls.append(button("Remove", () => {
    if (confirm("Remove event? Any references will need to be updated.")) change(() => delete events[eventName]);
  }, "danger"));
  const manual = tag("label", "Allow manual trigger");
  const checkbox = tag("input");
  checkbox.type = "checkbox";
  checkbox.checked = !!event.manual;
  checkbox.onchange = () => change(() => event.manual = checkbox.checked);
  manual.append(checkbox);
  panel.append(tabs, group("row", tag("h3", eventName), controls),
    group("fields", field(event, "collection", "Target collection"), manual,
      jsonField(event, "when", "Required fields", true), jsonField(event, "set", "Fields to update"),
      field(event, "webhook", "Webhook URL or destination:name (optional)", "text", true)),
    ...(draft.schema_version === 5 ? [jsonField(event, "webhook_data", "Loopback webhook data (optional)", true)] : []),
    ...(draft.messaging ? [jsonField(event, "publish", "Publish receipt (optional)", true)] : []),
    tag("p", "Webhooks run only when the exported scenario is started and an event succeeds. Use a trusted loopback receiver.", "note"));
}

// The operator's file paths stay private. Use a portable filename for the launch example.
function scriptFile(id) {
  return id.split(":")[0].replace("@", "-v") + ".bis";
}

function render() {
  const panel = el("panel");
  panel.replaceChildren();
  el("kind").textContent = "Schema " + draft.schema_version;
  el("add-route").disabled = draft.routes.length >= 128;
  el("data").hidden = draft.schema_version < 2;
  el("transforms").hidden = draft.schema_version !== 5;
  el("workflow").hidden = draft.schema_version < 3;
  el("contract").hidden = !draft.contract;
  for (const id of ["data", "workflow", "transforms", "contract"]) {
    if (section === id) el(id).setAttribute("aria-current", "true");
    else el(id).removeAttribute("aria-current");
  }
  routeList();
  if (section === "routes") routePanel(panel);
  if (section === "data") panel.append(tag("h2", "Initial data"),
    tag("p", "Map each collection name to an object of record keys and values. Each reset restores this data."),
    jsonField(draft, "initial_data", "Collections"));
  if (section === "workflow") workflowPanel(panel);
  if (section === "transforms") {
    panel.append(tag("h2", "Approved transformations"));
    if (!approved.length) panel.append(tag("p", "None approved. List available contracts with bis --list-transforms and ask the operator to enable the required version."));
    for (const { id, kind, input, output } of approved) {
      if (kind === "script") {
        panel.append(tag("h3", "Script · " + scriptFile(id)), tag("code", id),
          tag("p", "Pass exactly these input fields"), tag("code", JSON.stringify(input.fields)),
          tag("p", "Returned fields"), tag("code", JSON.stringify(output)),
          tag("p", "Example alias"), tag("code", JSON.stringify({rule: id})),
          tag("code", '{"transform":["rule",{"get":["body"]}]}'));
        continue;
      }
      panel.append(tag("h3", id), tag("p", input.type + " · " + input.bytes + " ASCII bytes · " + input.pattern),
        tag("code", JSON.stringify(output)));
    }
    const builtin = approved.find(item => item.kind !== "script");
    if (builtin) panel.append(tag("p", "Assign an alias, for example " + JSON.stringify({decode: builtin.id})),
      tag("code", '{"transform":["decode",{"get":["body","reference"]}]}'));
    panel.append(jsonField(draft, "transforms", "Transformation aliases", true));
  }
  if (section === "contract") panel.append(tag("h2", "Embedded contract"),
    tag("p", "The request contract and response rules are independent. Changing a rule leaves this snapshot intact."),
    button(draft.validate_responses ? "Disable response validation" : "Enable response validation",
      () => change(() => { draft.validate_responses = !draft.validate_responses; })),
    jsonField(draft, "contract", "OpenAPI"));
}

function addTemplate([key, type, title, description]) {
  const tile = button("", () => operation(async () => install(await api("templates/" + key))));
  tile.append(tag("span", type), tag("i", "↗"), tag("b", title), tag("small", description));
  el("templates").append(tile);
  return tile;
}
templates.forEach(addTemplate);
const references = addTemplate(["references", "Transformations", "Decode a reference", "Parse a fixed-width reference and issue a validation receipt."]);
references.hidden = true;
for (const id of ["data", "workflow", "transforms", "contract"]) {
  el(id).onclick = () => { section = id; render(); };
}
const catalog = "/admin/v1/scenarios";
async function listSaved() {
  const workspace = await api("/admin/v1/workspace");
  approved = await api("transforms");
  references.hidden = !approved.some(item => item.id === "fixed_reference@1");
  persistent = workspace.persistent;
  el("mode").textContent = persistent ? "SQLite workspace" : "In memory · cleared on server exit";
  const entries = await api(catalog);
  el("saved").hidden = !entries.length;
  el("catalog").replaceChildren(...entries.map(({ name, revision }) => {
    const path = catalog + "/" + name;
    const open = duplicate => operation(async () => {
      const doc = await api(path);
      if (doc.revision !== revision) throw new Error("Scenario changed. Reopen the library.");
      if (duplicate) {
        const copy = parse(doc.document);
        copy.name = name.slice(0, 59) + "-copy";
        install({ document: encode(copy), project: doc.project, warnings: doc.warnings }, true);
      } else install(doc);
    });
    const remove = () => operation(async () => {
      if (!confirm("Delete " + name + " from the catalog? Existing instances keep their revision.")) return;
      await api(path + "/" + revision, undefined, "DELETE");
      await listSaved();
    });
    return group("row", tag("strong", name + " · r" + revision),
      button("Edit", () => open(false)), button("Duplicate", () => open(true)), button("Delete", remove, "danger"));
  }));
}

async function storeDraft(launch) {
  const result = await api("validate", encode(draft));
  if (result.warnings.length && !confirm(result.warnings.join("\n") + "\nSave anyway?")) return;
  const expected = saved?.name === draft.name ? saved.revision : 0;
  saved = await api(catalog + "/" + draft.name + "/" + expected, project ? await pack(result.document) : result.document, "PUT");
  dirty = false;
  el("state").textContent = "Saved · r" + saved.revision;
  notice(persistent ? "Saved to the local database." : "Saved in memory. Export a copy before the server stops.");
  if (launch) {
    const instance = await api("/admin/v1/instances", JSON.stringify({ scenario: saved.name, revision: saved.revision }));
    location.assign("/dashboard?instance=" + instance.id);
  }
}

el("store").onclick = () => operation(() => storeDraft(false));
el("launch").onclick = () => operation(() => storeDraft(true));
el("library").onclick = () => { library(true); operation(listSaved); };
el("resume").onclick = () => library(false);
el("blank").onclick = blank;
el("add-route").onclick = () => change(() => {
  routeIndex = draft.routes.push(newRoute()) - 1;
  ruleIndex = 0;
  section = "routes";
});
el("name").oninput = () => { draft.name = el("name").value; edit(); };
function pack(document) {
  return api("project-export", JSON.stringify({ document, project }));
}
el("import-project").onclick = () => el("project-file").click();
el("project-file").onchange = () => operation(async () => {
  const file = el("project-file").files[0];
  el("project-file").value = "";
  if (!file) return;
  if (file.size > limit) throw new Error("Project exceeds 1 MiB.");
  install(await api("project-import", file));
});
el("export-project").onclick = () => operation(async () => {
  const link = document.createElement("a");
  link.href = URL.createObjectURL(await pack(encode(draft)));
  link.download = draft.name + ".bisproj";
  link.click();
  setTimeout(() => URL.revokeObjectURL(link.href), 30000);
  dirty = false;
  el("state").textContent = "Export requested";
  notice(project ? "Run bis test on the exported project to check its expectations." :
    "This scenario-only project has no tests. Add a replay plan before sharing it.");
});
el("open").onclick = () => { openapi = false; el("file").click(); };
el("openapi").onclick = () => { openapi = true; el("file").click(); };
el("file").onchange = () => operation(async () => {
  const file = el("file").files[0];
  el("file").value = "";
  if (!file) return;
  if (file.size > limit) throw new Error("File exceeds 1 MiB.");
  const text = new TextDecoder("utf-8", { fatal: true }).decode(await file.arrayBuffer());
  install(await api(openapi ? "openapi" : "validate", text), openapi);
});
el("validate").onclick = () => operation(() => validate(false));
el("export").onclick = () => operation(() => validate(true));
el("download").onclick = save;
el("close").onclick = () => el("preview").close();
window.addEventListener("beforeunload", event => {
  if (dirty) { event.preventDefault(); event.returnValue = true; }
});
library(true);
operation(listSaved);
