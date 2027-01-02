import { connectApp } from "./connection.js";
import { SAVING, WEBSITES, readSettings, replaceBrowserQuestion } from "./settings.js";
import { markShown, staysVisible, watchVisibility } from "./visible.js";

const DOWNLOAD = "https://github.com/HW1312/PassLocker/releases/latest";
const PRIVACY = "https://github.com/HW1312/PassLocker/blob/main/docs/PRIVACY.md";
const AGREED = "agreed";
const FIELDS = {
  username: "username",
  password: "password",
  code: "one-time code",
  card_number: "card number",
  card_code: "security code",
};
const FADE_OUT = 150;
const SHOW_NOTE_FOR = 1600;

const atField = window !== window.top;
const content = document.getElementById("content");
const footer = document.querySelector("footer");
const SWITCHES = [
  {
    input: document.getElementById("in-fields"),
    setting: "showInFields",
    needs: WEBSITES,
    title: "Show PassLocker in login fields?",
    text: "A small PassLocker button appears in the fields for logins and card numbers. Click it and pick an account or a card to fill it in, or get a strong password for a new account.\n\nFor this, the extension needs access to all websites. It only looks for these fields, on your PC. The address of a page goes to the PassLocker app only when you click the button.",
  },
  {
    input: document.getElementById("offer-to-save"),
    setting: "offerToSave",
    needs: SAVING,
    title: "Offer to save logins?",
    text: "After you log in or sign up somewhere, PassLocker asks whether to save the login. The browser itself then no longer asks.\n\nFor this, the extension needs access to all websites and their icons, and to this one privacy setting. It reads the username and password you submit and compares them with your vault, through the PassLocker app on this PC. It keeps them in memory for 3 minutes at most and never sends them over the internet.",
  },
];
const copyOf = (id) => document.getElementById(id).content.cloneNode(true);

document.documentElement.classList.toggle("at-field", atField);
const app = connectApp();
const { ask } = app;
let tab;
let page;
let address;
let opened = { isNew: false, isLogin: true, isCard: false };
let refreshOnReturn = false;
let clearing;

function tellPage(message) {
  page?.postMessage(message);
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
  markShown();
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

function continueLater() {
  if (!atField) chrome.runtime.sendMessage({ type: "continue", tabId: tab.id, url: tab.url }).catch(() => {});
}

async function openApp() {
  await ask({ type: "open" });
  if (!atField) close();
}

async function unlock() {
  continueLater();
  await openApp();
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
    not_allowed: ["Allow this browser in PassLocker", () => ask({ type: "find", url: address })],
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
      message("PassLocker is not running", "Open it and unlock it, then this list comes back.", button("Open PassLocker", unlock)),
    locked: () =>
      message("PassLocker is locked", "Unlock it, then this list comes back.", button("Unlock", unlock)),
    not_allowed: () =>
      message(
        "Confirm in PassLocker",
        "PassLocker asks whether this browser may fill in logins. Click “Allow” there, then this list comes back.",
        button("Show PassLocker", openApp),
      ),
    not_found: () =>
      message("This login is gone", "It was changed or deleted in PassLocker. Open this list again."),
  };
  const notConnected = () =>
    message(
      "PassLocker is not connected",
      "This extension needs the free PassLocker app for Windows.\nAlready installed? Update it and turn on “Allow the browser extension” in its settings.",
      link("Get PassLocker", DOWNLOAD),
    );
  if (status === "not_allowed") continueLater();
  show((problems[status] ?? notConnected)());
}

async function findFields() {
  const target = { tabId: tab.id, allFrames: true };
  await chrome.scripting.executeScript({ target, files: ["page.js"] });
  const frames = await chrome.scripting.executeScript({
    target,
    func: () => globalThis.passlocker?.look(),
  });
  const { origin } = new URL(tab.url);
  return frames
    .filter(({ result }) => result?.isOwnFrame)
    .map(({ documentId, result }) => ({ documentId, ...result }))
    .sort((a, b) => (b.origin === origin) - (a.origin === origin));
}

async function findFieldsAtAddress() {
  const { origin } = new URL(address);
  return (await findFields()).filter((frame) => frame.origin === origin);
}

function addressOf(frames) {
  const frame =
    frames.find(({ fields }) => fields.some((field) => field !== "username")) ??
    frames.find(({ fields }) => fields.length > 0);
  return !frame || frame.origin === new URL(tab.url).origin ? tab.url : frame.origin;
}

function pickFrame(frames, login) {
  const usable = (frame) => frame.fields.filter((field) => login.fields.includes(field));
  const [best] = frames
    .map((frame) => ({ documentId: frame.documentId, fields: usable(frame) }))
    .sort((a, b) => b.fields.length - a.fields.length);
  return best?.fields.length ? best : undefined;
}

async function fill(login, showAgain) {
  const frame = pickFrame(await findFieldsAtAddress(), login);
  if (!frame) {
    showAgain(message("Nothing to fill in here", "No matching field was found on this page. You can copy the login instead."));
    return;
  }
  const reply = await ask({ type: "fill", url: address, id: login.id, fields: frame.fields });
  if (reply.status !== "filled") {
    showProblem(reply.status);
    return;
  }
  await fillFrame(frame, reply.values, reply.copied_code);
}

async function fillFrame(frame, values, hasCopiedCode = false) {
  await chrome.scripting.executeScript({
    target: { tabId: tab.id, documentIds: [frame.documentId] },
    func: (values) => globalThis.passlocker.fill(values),
    args: [values],
  });
  if (hasCopiedCode) {
    const note = copyOf("note");
    note.querySelector("span").textContent = "One-time code copied. Paste it with Ctrl+V.";
    show(note);
    await new Promise((resolve) => setTimeout(resolve, SHOW_NOTE_FOR));
  }
  close();
}

const findNewFields = (frames) => frames.find(({ fields }) => fields.includes("fresh"));

async function fillNewPassword() {
  const frame = findNewFields(await findFieldsAtAddress());
  if (!frame) {
    close();
    return;
  }
  const reply = await ask({ type: "generate", url: address, longest: frame.longest });
  if (reply.status === "generated") {
    await fillFrame(frame, { fresh: reply.password });
  } else {
    showProblem(reply.status);
  }
}

async function copy(login, field, showAgain) {
  const reply = await ask({ type: "copy", url: address, id: login.id, field });
  if (reply.status === "copied") {
    showAgain(message("Copied", "PassLocker clears the clipboard in 30 seconds."));
  } else {
    showProblem(reply.status);
  }
}

function onClick(element, action) {
  element.addEventListener("click", async () => {
    if (await staysVisible()) attempt(action);
  });
}

function newPasswordRow() {
  const row = copyOf("login");
  row.querySelector(".name").textContent = "Use a strong password";
  row.querySelector(".detail").textContent = atField ? "" : "Stays in PassLocker under “Generator”";
  onClick(row.querySelector(".fill"), fillNewPassword);
  return row;
}

function loginRow(login, showAgain, { copyable, detailed, onlyCopies = false }) {
  const row = copyOf("login");
  row.querySelector(".name").textContent = login.username || login.title;
  if (login.detail) {
    row.querySelector(".detail").textContent = login.detail;
  } else if (login.username && detailed) {
    row.querySelector(".detail").textContent = login.title;
  }
  onClick(row.querySelector(".fill"), () =>
    onlyCopies ? copy(login, "card_number", showAgain) : fill(login, showAgain),
  );
  const copyableFields = copyable ? login.fields.filter((field) => field in FIELDS) : [];
  const copies = copyableFields.map((field) => {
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
  return login.title.toLowerCase() !== new URL(address).hostname.replace(/^www\./, "");
}

function showLogins(logins, cards, { isNew, paysInOtherFrame }) {
  const showWith = (...above) => {
    const list = document.createElement("ul");
    const copyable = above.length > 0;
    list.append(
      ...(isNew ? [newPasswordRow()] : []),
      ...logins.map((login) => loginRow(login, showWith, { copyable, detailed: needsDetail(login, logins) })),
      ...cards.map((card) => loginRow(card, showWith, { copyable, onlyCopies: paysInOtherFrame })),
    );
    show(...above, list);
  };
  if (cards.length > 0 && paysInOtherFrame) {
    showWith(
      message(
        "Copy your card here",
        "This shop asks for the card in a protected frame of its payment service. PassLocker cannot fill that in.",
      ),
    );
  } else {
    showWith();
  }
}

function showNoLogins(url) {
  if (atField) {
    showActionAtField(`No ${opened.isCard ? "card" : "login"} saved. Open PassLocker`, openApp);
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
    "When you click the icon, the extension reads the address of the page you are on and looks for its fields for logins and payment cards. It passes the address to the PassLocker app on this PC and fills in the login or card you pick.\n\nThe extension sends nothing over the internet and stores no logins or cards.";
  return new Promise((resolve) => {
    const privacy = link("Privacy policy", PRIVACY, "privacy");
    show(message("What this extension does", text, privacy, button("Agree and continue", resolve)));
    content.querySelector("button").focus({ focusVisible: false });
  });
}

function offerSwitch({ input, setting, needs, title, text }) {
  input.checked = false;
  footer.hidden = true;
  const turnOn = async () => {
    chrome.storage.local.set({ ...switchedOn(), [setting]: true });
    if (await chrome.permissions.request(needs)) close();
  };
  show(message(title, text, link("Privacy policy", PRIVACY, "privacy"), button("Turn on", turnOn)));
}

function switchedOn() {
  return Object.fromEntries(SWITCHES.map(({ input, setting }) => [setting, input.checked]));
}

async function turnOff() {
  const settings = switchedOn();
  await chrome.storage.local.set(settings);
  if (!settings.offerToSave) {
    await replaceBrowserQuestion(false);
    await chrome.permissions.remove({ permissions: SAVING.permissions });
  }
  if (!Object.values(settings).includes(true)) await chrome.permissions.remove(WEBSITES);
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
    const settings = await readSettings();
    for (const { input, setting } of SWITCHES) input.checked = settings[setting];
    footer.hidden = false;
    chrome.runtime.sendMessage({ type: "opened" }).catch(() => {});
  }
  tab = await findTab();
  const url = URL.canParse(tab?.url) ? new URL(tab.url) : undefined;
  if (!["http:", "https:"].includes(url?.protocol)) {
    show(message("No website here", "Open the page you want to log in to, then click this icon again."));
    return;
  }
  const allFrames = atField ? [] : await findFields().catch(() => []);
  address = atField ? opened.origin : addressOf(allFrames);
  const frames = allFrames.filter(({ origin }) => origin === new URL(address).origin);
  document.getElementById("site").textContent = new URL(address).host;
  const isCard = atField ? opened.isCard : frames.some(({ fields }) => fields.includes("card_number"));
  const paysInOtherFrame = !isCard && allFrames.some((frame) => frame.paysInOtherFrame);
  const reply = await ask({ type: "find", url: address, quiet, cards: isCard || paysInOtherFrame });
  if (reply.status !== "logins") {
    showProblem(reply.status);
    return;
  }
  const isNew = atField ? opened.isNew : findNewFields(frames) !== undefined;
  const logins = opened.isLogin ? reply.logins : [];
  const cards = reply.cards ?? [];
  if (logins.length > 0 || cards.length > 0 || isNew) {
    showLogins(logins, cards, { isNew, paysInOtherFrame });
  } else {
    showNoLogins(url);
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

for (const option of SWITCHES) {
  option.input.addEventListener("change", () => (option.input.checked ? offerSwitch(option) : turnOff()));
}

function onPageMessage(message) {
  if (message.type === "open") {
    clearTimeout(clearing);
    const { origin, isNew, isLogin, isCard } = message;
    opened = { origin, isNew, isLogin, isCard };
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
  page = chrome.tabs.connect(tab.id, { name: location.hash.slice(1) });
  page.onMessage.addListener(onPageMessage);
  page.onDisconnect.addListener(() => (page = undefined));
}

if (atField) {
  let left = false;
  window.addEventListener("blur", () => (left = true));
  window.addEventListener("focus", () => {
    if (left && refreshOnReturn) attempt(() => start({ quiet: true }));
    else if (document.activeElement === document.body) focusFirst();
    left = false;
  });
  watchVisibility(content);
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

if (atField || localStorage.getItem(AGREED)) app.open();
attempt(atField ? prepare : start);
