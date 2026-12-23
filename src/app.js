"use strict";

const el = id => document.getElementById(id);
const endpoint = "/admin/v1/instances";
let current = null;
let busy = false;

function node(tag, text) {
  const item = document.createElement(tag);
  item.textContent = text;
  return item;
}

async function request(path, method = "GET", data, base = endpoint) {
  const response = await fetch(base + path, {
    method, cache: "no-store", mode: "same-origin", signal: AbortSignal.timeout(15000),
    headers: data ? { "Content-Type": "application/json" } : {},
    body: JSON.stringify(data)
  });
  if (response.status === 204) return;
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
  current = snapshot;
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
  el("controls").hidden = !flow;
  el("advance").hidden = flow?.clock !== "virtual";
  el("trigger").hidden = !Object.keys(manual_events).length;
  options("event", Object.keys(manual_events).sort(), previous("event"));
  showTargets(previous("target"));
  showHistory(history);
}

function message(text, error = false) {
  el("notice").textContent = text;
  el("notice").classList.toggle("error", error);
}

async function refresh(id) {
  const workspace = await request("/admin/v1/workspace", "GET", undefined, "");
  el("mode").textContent = workspace.persistent ? "SQLite workspace" : "In memory · cleared on exit";
  const catalog = await request("/admin/v1/scenarios", "GET", undefined, "");
  const previous = el("catalog").value;
  el("catalog").replaceChildren(new Option(workspace.startup + " · startup", ""),
    ...catalog.map(s => new Option(scenarioLabel(s), JSON.stringify({ scenario: s.name, revision: s.revision }))));
  if ([...el("catalog").options].some(o => o.value === previous)) el("catalog").value = previous;
  const instances = await request("");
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
run(() => Number(new URLSearchParams(location.search).get("instance")) || null);
