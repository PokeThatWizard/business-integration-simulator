"use strict";

// Keep the key in this document's closure. Never follow a redirect with it.
const bisAccess = (() => {
  let key;
  async function send(path, options = {}) {
    const url = new URL(path, location.origin);
    if (url.origin !== location.origin || !url.pathname.startsWith("/admin/v1/")) {
      throw new Error("Invalid management path");
    }
    const headers = new Headers(options.headers);
    if (key) headers.set("X-BIS-Key", key);
    return fetch(url, { ...options, headers, mode: "same-origin", redirect: "error",
      cache: "no-store", credentials: "omit" });
  }
  async function identify() {
    const session = () => send("/admin/v1/session", { signal: AbortSignal.timeout(15000) });
    const first = await session();
    if (first.ok) return first.json();
    if (first.status !== 401) throw new Error("Workspace unavailable");
    return new Promise(resolve => {
      const dialog = document.createElement("dialog");
      dialog.className = "signin";
      const title = document.createElement("h2");
      title.textContent = "Shared workspace";
      const label = document.createElement("label");
      label.textContent = "Simulator key";
      const input = document.createElement("input");
      input.type = "password";
      input.autocomplete = "off";
      input.id = "simulator-key";
      label.append(input);
      const note = document.createElement("p");
      note.textContent = "Access ends when you leave this page.";
      const login = document.createElement("button");
      login.textContent = "Sign in";
      login.className = "primary";
      login.onclick = async () => {
        if (login.disabled) return;
        login.disabled = true;
        try {
          key = input.value.trim();
          input.value = "";
          if (!/^[a-f0-9]{64}$/.test(key)) throw new Error("Check your simulator key.");
          const response = await session();
          if (!response.ok) throw new Error(response.status === 429 ? "Request limit reached." : "Check your simulator key.");
          const result = await response.json();
          dialog.close();
          dialog.remove();
          resolve(result);
        } catch (error) {
          key = undefined;
          note.textContent = error.message;
          login.disabled = false;
          input.focus();
        }
      };
      input.onkeydown = event => { if (event.key === "Enter") login.click(); };
      dialog.oncancel = event => event.preventDefault();
      dialog.append(title, label, note, login);
      document.body.append(dialog);
      dialog.showModal();
    });
  }
  const ready = identify();
  window.addEventListener("pagehide", () => { key = undefined; });
  window.addEventListener("pageshow", event => { if (event.persisted) location.reload(); });
  return { ready, async request(path, options) { await ready; return send(path, options); } };
})();
