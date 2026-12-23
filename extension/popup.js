const HOST = "com.hw1312.passlocker";
const DOWNLOAD = "https://github.com/HW1312/PassLocker/releases/latest";
const PRIVACY = "https://github.com/HW1312/PassLocker/blob/main/docs/PRIVACY.md";
const WEBSITES = { origins: ["https://*/*"] };
const AGREED = "agreed";
const FIELDS = { username: "username", password: "password", code: "one-time code" };
const VISIBLE_BEFORE_CLICK = 250;
const FADE_OUT = 150;

const atField = window !== window.top;
const content = document.getElementById("content");
const footer = document.querySelector("footer");
const inFields = document.getElementById("in-fields");
const copyOf = (id) => document.getElementById(id).content.cloneNode(true);

document.documentElement.classList.toggle("at-field", atField);
const listId = location.hash.slice(1);
const unanswered = [];
let tab;
let port;
let visibleSince;
let shownAt;
let refreshOnReturn = false;
let clearing;

function connect() {
  port = chrome.runtime.connectNative(HOST);
  port.onMessage.addListener((reply) => unanswered.shift()?.resolve(reply));
  port.onDisconnect.addListener(() => {
    const error = new Error(chrome.runtime.lastError?.message ?? "The native messaging host is gone.");
    port = undefined;
    unanswered.splice(0).forEach(({ reject }) => reject(error));
  });
}

function ask(message) {
  if (!port) connect();
  return new Promise((resolve, reject) => {
    unanswered.push({ resolve, reject });
    port.postMessage(message);
  });
}

function tellPage(message) {
  return chrome.tabs.sendMessage(tab.id, { ...message, list: listId }).catch(() => {});
}

function message(title, text, ...actions) {
  const shown = copyOf("message");
  shown.querySelector("h1").textContent = title;
  shown.querySelector("p").textContent = text;
  shown.querySelector("section").append(...actions);
  return shown;
}

function button(label, onClick) {
  const element = document.createElement("button");
  element.type = "button";
  element.className = "action";
  element.textContent = label;
  element.addEventListener("click", () => attempt(onClick));
  return element;
}

function link(label, address, className = "action") {
  const element = document.createElement("a");
  element.className = className;
  element.textContent = label;
  element.href = address;
  element.target = "_blank";
  return element;
}

function show(...elements) {
  content.replaceChildren(...elements);
  shownAt = performance.now();
  if (atField) {
    tellPage({ type: "size", height: Math.ceil(document.body.getBoundingClientRect().height) });
    if (document.hasFocus()) focusFirst();
  } else {
    content.querySelector("button, a")?.focus({ focusVisible: false });
  }
}

function focusFirst() {
  content.querySelector(".fill")?.focus({ focusVisible: false });
}

function close() {
  if (atField) {
    tellPage({ type: "close" });
  } else {
    window.close();
  }
}

async function openApp() {
  await ask({ type: "open" });
  if (!atField) close();
}

function showActionAtField(label, action) {
  const row = copyOf("login");
  row.querySelector(".name").textContent = label;
  row.querySelector(".tag").remove();
  row.querySelector(".fill").addEventListener("click", () => attempt(action));
  const list = document.createElement("ul");
  list.append(row);
  show(list);
  refreshOnReturn = true;
}

function showProblemAtField(status) {
  const actions = {
    not_running: ["Open PassLocker", openApp],
    locked: ["Unlock PassLocker", openApp],
    not_allowed: ["Allow this browser in PassLocker", () => ask({ type: "find", url: tab.url })],
  };
  const notConnected = ["PassLocker is not connected", () => window.open(DOWNLOAD)];
  showActionAtField(...(actions[status] ?? notConnected));
}

function showProblem(status) {
  if (atField) {
    showProblemAtField(status);
    return;
  }
  const problems = {
    not_running: () =>
      message("PassLocker is not running", "Open it and unlock it, then click this icon again.", button("Open PassLocker", openApp)),
    locked: () =>
      message("PassLocker is locked", "Unlock it, then click this icon again.", button("Unlock", openApp)),
    not_allowed: () =>
      message(
        "Confirm in PassLocker",
        "PassLocker asks whether this browser may fill in logins. Click “Allow” there, then click this icon again.",
        button("Show PassLocker", openApp),
      ),
    not_found: () =>
      message("This login is gone", "It was changed or deleted in PassLocker. Open this list again."),
  };
  const notConnected = () =>
    message(
      "PassLocker is not connected",
      "This extension needs the free PassLocker app for Windows.\nAlready installed? Turn on “Allow the browser extension” in its settings.",
      link("Get PassLocker", DOWNLOAD),
    );
  show((problems[status] ?? notConnected)());
}

async function findFields() {
  const target = { tabId: tab.id, allFrames: true };
  await chrome.scripting.executeScript({ target, files: ["page.js"] });
  const frames = await chrome.scripting.executeScript({
    target,
    func: () => globalThis.passlocker?.look(),
  });
  const origin = new URL(tab.url).origin;
  return frames
    .filter(({ result }) => result?.origin === origin && result.fields.length > 0)
    .map(({ documentId, result }) => ({ documentId, fields: result.fields }));
}

function pickFrame(frames, login) {
  const usable = (frame) => frame.fields.filter((field) => login.fields.includes(field));
  const [best] = frames
    .map((frame) => ({ documentId: frame.documentId, fields: usable(frame) }))
    .sort((a, b) => b.fields.length - a.fields.length);
  return best?.fields.length ? best : undefined;
}

async function fill(login, showAgain) {
  const frame = pickFrame(await findFields(), login);
  if (!frame) {
    showAgain(message("Nothing to fill in here", "No matching field was found on this page. You can copy the login instead."));
    return;
  }
  const reply = await ask({ type: "fill", url: tab.url, id: login.id, fields: frame.fields });
  if (reply.status !== "filled") {
    showProblem(reply.status);
    return;
  }
  await chrome.scripting.executeScript({
    target: { tabId: tab.id, documentIds: [frame.documentId] },
    func: (values) => globalThis.passlocker.fill(values),
    args: [reply.values],
  });
  close();
}

async function copy(login, field, showAgain) {
  const reply = await ask({ type: "copy", url: tab.url, id: login.id, field });
  if (reply.status === "copied") {
    showAgain(message("Copied", "PassLocker clears the clipboard in 30 seconds."));
  } else {
    showProblem(reply.status);
  }
}

function isReallyVisible() {
  return !atField || performance.now() - Math.max(visibleSince, shownAt) >= VISIBLE_BEFORE_CLICK;
}

async function staysVisible() {
  while (!isReallyVisible()) {
    if (visibleSince === undefined) return false;
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  return true;
}

function loginRow(login, showAgain, { copyable, detailed }) {
  const onClick = (element, action) =>
    element.addEventListener("click", async () => {
      if (await staysVisible()) attempt(action);
    });
  const row = copyOf("login");
  row.querySelector(".name").textContent = login.username || login.title;
  if (login.username && detailed) {
    row.querySelector(".detail").textContent = login.title;
  }
  onClick(row.querySelector(".fill"), () => fill(login, showAgain));
  const copies = (copyable ? login.fields : []).map((field) => {
    const element = document.createElement("button");
    element.type = "button";
    element.className = "copy";
    element.title = `Copy ${FIELDS[field]}`;
    element.ariaLabel = `Copy ${FIELDS[field]} of ${login.title}`;
    element.append(copyOf(`icon-${field}`));
    onClick(element, () => copy(login, field, showAgain));
    return element;
  });
  row.querySelector(".copies").append(...copies);
  return row;
}

function needsDetail(login, logins) {
  if (atField) return logins.filter(({ username }) => username === login.username).length > 1;
  return login.title.toLowerCase() !== new URL(tab.url).hostname.replace(/^www\./, "");
}

function showLogins(logins) {
  const showWith = (...above) => {
    const list = document.createElement("ul");
    const copyable = above.length > 0;
    list.append(
      ...logins.map((login) => loginRow(login, showWith, { copyable, detailed: needsDetail(login, logins) })),
    );
    show(...above, list);
  };
  showWith();
}

function showNoLogins(url) {
  if (atField) {
    showActionAtField("No login saved. Open PassLocker", openApp);
    return;
  }
  const text =
    url.protocol === "http:"
      ? "This page is not encrypted. PassLocker only offers logins here whose website is saved with http://."
      : "Add it in PassLocker, with this website, to fill it in here.";
  show(message("No login for this website", text, button("Open PassLocker", openApp)));
}

function agree() {
  const text =
    "When you click the icon, the extension reads the address of the page you are on and looks for its login fields. It passes the address to the PassLocker app on this PC and fills in the login you pick.\n\nThe extension sends nothing over the internet and stores no logins.";
  return new Promise((resolve) => {
    const privacy = link("Privacy policy", PRIVACY, "privacy");
    show(message("What this extension does", text, privacy, button("Agree and continue", resolve)));
    content.querySelector("button").focus({ focusVisible: false });
  });
}

function offerInFields() {
  inFields.checked = false;
  footer.hidden = true;
  const text =
    "A small PassLocker button appears in login fields. Click it and pick an account to fill it in.\n\nFor this, the browser asks you to give the extension access to all websites. It only looks for login fields, on your PC. The address of a page goes to the PassLocker app only when you click the button.";
  const turnOn = async () => {
    if (await chrome.permissions.request(WEBSITES)) close();
  };
  show(message("Show PassLocker in login fields?", text, button("Turn on", turnOn)));
}

async function findTab() {
  if (atField) return chrome.tabs.getCurrent();
  const [active] = await chrome.tabs.query({ active: true, currentWindow: true });
  return active;
}

async function start({ quiet = false } = {}) {
  refreshOnReturn = false;
  if (!atField) {
    if (!localStorage.getItem(AGREED)) {
      await agree();
      localStorage.setItem(AGREED, "yes");
    }
    inFields.checked = await chrome.permissions.contains(WEBSITES);
    footer.hidden = false;
  }
  tab = await findTab();
  const url = URL.canParse(tab?.url) ? new URL(tab.url) : undefined;
  if (!["http:", "https:"].includes(url?.protocol)) {
    show(message("No website here", "Open the page you want to log in to, then click this icon again."));
    return;
  }
  document.getElementById("site").textContent = url.host;
  const reply = await ask({ type: "find", url: tab.url, quiet });
  if (reply.status !== "logins") {
    showProblem(reply.status);
  } else if (reply.logins.length === 0) {
    showNoLogins(url);
  } else {
    showLogins(reply.logins);
  }
}

async function attempt(action) {
  try {
    await action();
  } catch (error) {
    if (/native/i.test(error.message)) {
      showProblem();
    } else if (atField) {
      close();
    } else {
      show(message("This page cannot be filled in", "The browser does not let extensions work here, or the page has changed. Reload it and try again."));
    }
  }
}

inFields.addEventListener("change", () => {
  if (inFields.checked) {
    offerInFields();
  } else {
    chrome.permissions.remove(WEBSITES);
  }
});

function onPageMessage(message, sender) {
  if (sender.tab?.id !== tab.id || message.list !== listId) return;
  if (message.type === "open") {
    clearTimeout(clearing);
    content.replaceChildren(copyOf("waiting"));
    attempt(start);
  } else if (message.type === "closed") {
    refreshOnReturn = false;
    clearing = setTimeout(() => content.replaceChildren(copyOf("waiting")), FADE_OUT);
  }
}

async function prepare() {
  content.append(copyOf("waiting"));
  tab = await findTab();
  chrome.runtime.onMessage.addListener(onPageMessage);
  tellPage({ type: "ready" });
}

if (atField) {
  let left = false;
  window.addEventListener("blur", () => (left = true));
  window.addEventListener("focus", () => {
    if (left && refreshOnReturn) attempt(() => start({ quiet: true }));
    else if (document.activeElement === document.body) focusFirst();
    left = false;
  });
  const watch = new IntersectionObserver(
    ([entry]) => {
      visibleSince = entry.isVisible ? (visibleSince ?? performance.now()) : undefined;
    },
    { threshold: 0.9, trackVisibility: true, delay: 100 },
  );
  watch.observe(content);
  window.addEventListener("keydown", (event) => {
    const rows = [...content.querySelectorAll(".fill")];
    const step = { ArrowDown: 1, ArrowUp: -1 }[event.key];
    if (event.key === "Escape") {
      close();
    } else if (step) {
      event.preventDefault();
      rows.at((rows.indexOf(document.activeElement) + step) % rows.length).focus();
    }
  });
}

if (atField || localStorage.getItem(AGREED)) connect();
attempt(atField ? prepare : start);
