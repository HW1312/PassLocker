import { markShown, staysVisible, watchVisibility } from "./visible.js";

const SHOW_RESULT_FOR = 1600;
const ICON_TRIES = 4;
const ICON_PAUSE = 700;
const UNKNOWN_PAGE = "https://unknown.invalid";
const HIDDEN = "••••••••••";
const CONNECT = {
  locked: ["PassLocker is locked. Unlock it to save this login.", "Unlock PassLocker"],
  not_running: ["PassLocker is not running. Open it to save this login.", "Open PassLocker"],
  not_allowed: ["PassLocker first wants to know whether this browser may save logins.", "Answer in PassLocker"],
};

const get = (id) => document.getElementById(id);
const content = get("content");
const copyOf = (id) => get(id).content.cloneNode(true);
const tell = (message) => chrome.runtime.sendMessage(message);
const tab = await chrome.tabs.getCurrent();
let status;
let refreshOnReturn = false;

function askPage(message) {
  return chrome.tabs.sendMessage(tab.id, message, { frameId: 0 }).catch(() => undefined);
}

const close = () => askPage({ type: "offer-close" });

function show(heading, ...elements) {
  get("title").textContent = heading;
  content.replaceChildren(...elements);
  markShown();
  askPage({ type: "offer-size", height: Math.ceil(document.body.getBoundingClientRect().height) });
}

function finish(heading, isDone = true) {
  get("dismiss").hidden = true;
  if (isDone) {
    get("tile").className = "is-done";
    for (const element of get("tile").children) element.toggleAttribute("hidden", element.id !== "done");
  }
  show(heading);
  setTimeout(close, SHOW_RESULT_FOR);
}

async function act(message, heading) {
  if (!(await staysVisible())) return;
  const reply = await tell(message);
  if (reply?.status === "saved") finish(heading);
  else if (reply?.status in CONNECT) await refresh();
  else finish("This could not be saved", false);
}

function drawTile(site) {
  const name = site.replace(/^www\./, "");
  const hash = [...new TextEncoder().encode(name)].reduce((sum, byte) => (Math.imul(sum, 31) + byte) >>> 0, 0);
  get("tile").style.setProperty("--hue", (hash % 12) * 30);
  get("letter").textContent = name[0].toUpperCase();
  get("site").textContent = name;
}

function iconAddress(page) {
  const address = new URL(chrome.runtime.getURL("/_favicon/"));
  address.search = new URLSearchParams({ pageUrl: page, size: 32 });
  return address.href;
}

async function readIcon(page) {
  return new Uint8Array(await (await fetch(iconAddress(page))).arrayBuffer()).toString();
}

async function findIcon(pages) {
  const placeholder = await readIcon(UNKNOWN_PAGE);
  for (let tries = 0; tries < ICON_TRIES; tries++) {
    for (const page of pages) {
      if ((await readIcon(page)) !== placeholder) return iconAddress(page);
    }
    await new Promise((resolve) => setTimeout(resolve, ICON_PAUSE));
  }
  return undefined;
}

async function drawIcon({ site, url }) {
  const icon = get("site-icon");
  const isSamePage = new URL(tab.url).host === site;
  const address = await findIcon(isSamePage ? [tab.url, url] : [url]);
  if (!address) return;
  icon.src = address;
  await icon.decode();
  if (get("tile").classList.contains("is-done")) return;
  icon.hidden = false;
  get("letter").hidden = true;
  get("tile").classList.add("has-icon");
}

function row(login) {
  const shown = copyOf("login");
  shown.querySelector(".name").textContent = login.username || login.title;
  shown.querySelector(".detail").textContent = login.username ? login.title : "";
  shown.querySelector(".fill").addEventListener("click", () => {
    act({ type: "save", replace: login.id }, "Password updated");
  });
  return shown;
}

async function reveal(button, password) {
  const isShown = password.classList.toggle("is-shown");
  password.textContent = isShown ? ((await tell({ type: "reveal" })) ?? HIDDEN) : HIDDEN;
  button.title = button.ariaLabel = isShown ? "Hide password" : "Show password";
}

function showOffer({ username, logins }) {
  const shown = copyOf("ask");
  const form = shown.querySelector("form");
  const name = shown.querySelector(".username");
  const main = shown.querySelector(".action");
  const buttons = form.elements;
  const [only] = logins;
  name.value = only ? only.username || only.title : username;
  name.readOnly = logins.length === 1;
  main.textContent = only ? "Update" : "Save";
  if (only) shown.querySelector("#password-label").textContent = "New password";
  buttons.new.hidden = !only;
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    if (only) act({ type: "save", replace: only.id }, "Password updated");
    else act({ type: "save", username: name.value.trim() }, "Login saved");
  });
  buttons.new.addEventListener("click", () => act({ type: "save" }, "Login saved"));
  buttons.never.addEventListener("click", () => act({ type: "never" }, "PassLocker will not ask here again"));
  buttons.reveal.addEventListener("click", () => reveal(buttons.reveal, form.querySelector(".password")));
  if (logins.length > 1) {
    main.remove();
    shown.querySelector(".card").replaceChildren(...logins.map(row));
  }
  const headings = ["Save this login?", "Update the password?"];
  show(headings[logins.length] ?? "Which password changed?", shown);
}

function showConnect() {
  const shown = copyOf("connect");
  const [text, label] = CONNECT[status];
  shown.querySelector("p").textContent = text;
  shown.querySelector(".action").textContent = label;
  shown.querySelector("form").addEventListener("submit", async (event) => {
    event.preventDefault();
    if (!(await staysVisible())) return;
    const before = status;
    await refresh();
    if (status !== before) return;
    refreshOnReturn = true;
    await tell({ type: "connect", status });
  });
  show("Save this login?", shown);
}

async function refresh() {
  refreshOnReturn = false;
  const offer = await tell({ type: "look" });
  status = offer?.status;
  if (!offer) {
    close();
    return;
  }
  drawTile(offer.site);
  if (status in CONNECT) showConnect();
  else showOffer(offer);
  drawIcon(offer).catch(() => {});
}

get("dismiss").addEventListener("click", async () => {
  await tell({ type: "dismiss", isSilenced: status in CONNECT });
  close();
});
window.addEventListener("focus", () => {
  if (refreshOnReturn) refresh();
});
watchVisibility(document.body);
refresh();
