const $ = (id) => document.getElementById(id);
const [tab] = await chrome.tabs.query({ active: true, currentWindow: true });

async function connect() {
  const r = await chrome.runtime.sendMessage({ type: "ping" });
  const closed = !r.ok && /not running/i.test(r.error);
  $("status").textContent = r.ok ? "Connected to Tributary" : closed ? "Tributary is closed. Start it on your PC, then open this again." : r.error;
  // Asking for a code would mislead when the app is simply closed.
  $("pair").hidden = r.ok || closed;
}

async function send(url, extra) {
  const r = await chrome.runtime.sendMessage({ type: "send", url, page: tab.url, extra });
  $("status").textContent = r.ok ? "Sent to Tributary" : r.error;
}

$("pair").addEventListener("submit", async (e) => {
  e.preventDefault();
  await chrome.storage.local.set({ token: $("token").value.trim() });
  await connect();
});

for (const id of ["capture", "autoRefresh", "videoButton"]) {
  $(id).checked = (await chrome.storage.local.get(id))[id] ?? true;
  $(id).addEventListener("change", () => chrome.storage.local.set({ [id]: $(id).checked }));
}

const found = (await chrome.storage.session.get(`tab${tab.id}`))[`tab${tab.id}`] ?? [];
for (const f of [...found].reverse()) {
  const item = document.createElement("li");
  const name = document.createElement("span");
  name.textContent = f.filename || f.url;
  name.title = f.url;
  const size = document.createElement("small");
  size.textContent = f.kind === "stream" ? "stream" : f.size ? `${(f.size / 1048576).toFixed(1)} MB` : "";
  const button = document.createElement("button");
  button.textContent = "Download";
  const streamName = f.kind === "stream" ? { media: true, filename: tab.title } : {};
  button.addEventListener("click", () => send(f.url, streamName));
  item.append(name, size, button);
  $("found").append(item);
}
if (!found.length) {
  const empty = document.createElement("li");
  empty.className = "empty";
  empty.textContent = "Nothing yet. Play the video or reload the page.";
  $("found").append(empty);
}

$("page").addEventListener("click", () => send(tab.url, { media: true, filename: tab.title }));
await connect();
