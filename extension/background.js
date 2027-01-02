import { connectApp } from "./connection.js";
import { HOST, VERSION, WEBSITES, readSettings, replaceBrowserQuestion } from "./settings.js";

const FIELDS = "login-fields";
const SAVING = "save-logins";
const KEPT_FOR = 3 * 60_000;
const SWEEP_PAUSE = 15_000;
const SILENCED = "silenced";
const CONNECTABLE = ["locked", "not_running", "not_allowed"];
const DISCONNECTED = ["not_connected", "turned_off"];
const LONGEST_WAIT = 2 * 60_000;
const WAIT_PAUSE = 600;
const POPUP_TRIES = 8;
const POPUP_PAUSE = 250;
const AFTER_LEAVING = 1000;

const script = (id, file) => ({
  id,
  matches: WEBSITES.origins,
  js: ["page.js", file],
  allFrames: true,
  runAt: "document_start",
});
const SCRIPTS = [script(FIELDS, "field.js"), script(SAVING, "submit.js")];

async function forEachTab(action) {
  const tabs = await chrome.tabs.query({});
  await Promise.allSettled(tabs.map(action));
}

async function update() {
  const { showInFields, offerToSave } = await readSettings();
  const wanted = { [FIELDS]: showInFields, [SAVING]: offerToSave };
  const registered = await chrome.scripting.getRegisteredContentScripts();
  for (const script of SCRIPTS) {
    const { id, js: files } = script;
    const isOn = registered.some((other) => other.id === id);
    if (wanted[id] && !isOn) {
      await chrome.scripting.registerContentScripts([script]);
      await forEachTab((tab) =>
        chrome.scripting.executeScript({ target: { tabId: tab.id, allFrames: true }, files }),
      );
    } else if (!wanted[id] && isOn) {
      await chrome.scripting.unregisterContentScripts({ ids: [id] });
      await forEachTab((tab) => chrome.tabs.sendMessage(tab.id, { type: "remove", id }));
    }
  }
  await replaceBrowserQuestion(offerToSave && (await isConnected()));
}

let updating = Promise.resolve();
const sync = () => (updating = updating.then(update, update));

const loginKey = (tabId) => `login-${tabId}`;
const nameKey = (tabId) => `name-${tabId}`;
const siteOf = (url) => new URL(url).host;

async function read(key) {
  const { [key]: value } = await chrome.storage.session.get(key);
  return value;
}

async function kept(key) {
  const value = await read(key);
  return value?.until > Date.now() ? value : undefined;
}

async function keep(key, value) {
  await chrome.storage.session.set({ [key]: { ...value, until: Date.now() + KEPT_FOR } });
  forgetLater();
}

function forget(tabId) {
  return chrome.storage.session.remove([loginKey(tabId), nameKey(tabId)]);
}

async function sweep() {
  const all = Object.entries(await chrome.storage.session.get()).filter(([key]) => key !== SILENCED);
  const old = all.filter(([, { until }]) => until <= Date.now());
  await chrome.storage.session.remove(old.map(([key]) => key));
  return all.length > old.length;
}

let isSweeping = false;
async function forgetLater() {
  if (isSweeping) return;
  isSweeping = true;
  try {
    while (await sweep()) await new Promise((resolve) => setTimeout(resolve, SWEEP_PAUSE));
  } finally {
    isSweeping = false;
  }
}

async function askApp(message) {
  try {
    return await chrome.runtime.sendNativeMessage(HOST, { ...message, version: VERSION });
  } catch {
    return { status: "not_connected" };
  }
}

async function isConnected() {
  const { status } = await askApp({ type: "find", url: "https://localhost", quiet: true });
  return !DISCONNECTED.includes(status);
}

async function look(tabId) {
  const login = await kept(loginKey(tabId));
  if (!login) return undefined;
  const { url, username, password } = login;
  const site = siteOf(url);
  const { status, logins = [] } = await askApp({ type: "check", url, username, password });
  await replaceBrowserQuestion(!DISCONNECTED.includes(status));
  const isSilenced = ((await read(SILENCED)) ?? []).includes(site);
  if (status !== "unsaved" && (!CONNECTABLE.includes(status) || isSilenced)) {
    await forget(tabId);
    return undefined;
  }
  return { site, url, username, status, logins };
}

async function offer(tabId) {
  if (await look(tabId)) await chrome.tabs.sendMessage(tabId, { type: "offer" }, { frameId: 0 });
}

async function asksForPassword(tabId, frameId) {
  try {
    const [{ result }] = await chrome.scripting.executeScript({
      target: { tabId, frameIds: [frameId] },
      func: () => globalThis.passlocker.asksForPassword(),
    });
    return result;
  } catch {
    return false;
  }
}

const pause = (time) => new Promise((resolve) => setTimeout(resolve, time));
let waiting;

async function reopenPopup(tabId, url) {
  for (let tries = 0; tries < POPUP_TRIES; tries++) {
    const tab = await chrome.tabs.get(tabId);
    if (!tab.active || tab.url !== url) return;
    try {
      await chrome.action.openPopup({ windowId: tab.windowId });
      return;
    } catch {
      await pause(POPUP_PAUSE);
    }
  }
}

async function continueLater({ tabId, url }) {
  const wait = {};
  waiting = wait;
  const until = Date.now() + LONGEST_WAIT;
  const app = connectApp();
  let hasAsked = false;
  try {
    while (waiting === wait && Date.now() < until) {
      await pause(WAIT_PAUSE);
      const { status } = await app.ask({ type: "find", url, quiet: true });
      if (waiting !== wait) return;
      if (status === "logins") {
        await reopenPopup(tabId, url);
        return;
      }
      if (!CONNECTABLE.includes(status)) return;
      if (status === "not_allowed" && !hasAsked) {
        hasAsked = true;
        await app.ask({ type: "find", url });
      }
    }
  } finally {
    app.close();
  }
}

const FROM_POPUP = {
  continue: continueLater,
  async opened() {
    waiting = undefined;
  },
};

const FROM_WEBSITE = {
  async named({ username }, { tab, url }) {
    await keep(nameKey(tab.id), { url, username });
  },
  async submitted({ username, password, isNew }, { tab, url }) {
    const named = await kept(nameKey(tab.id));
    const before = named && siteOf(named.url) === siteOf(url) ? named.username : "";
    await keep(loginKey(tab.id), { url, username: username || before, password, isNew });
  },
  async settled(_, { tab }) {
    await offer(tab.id);
  },
  async left(_, { tab, frameId }) {
    if (tab.status === "loading") return;
    await pause(AFTER_LEAVING);
    if (!(await asksForPassword(tab.id, frameId))) await offer(tab.id);
  },
  async arrived({ asksForPassword }, { tab }) {
    const login = await kept(loginKey(tab.id));
    if (!login) return;
    if (asksForPassword && !login.isNew) await forget(tab.id);
    else await offer(tab.id);
  },
};

const FROM_OFFER = {
  look: (_, { tab }) => look(tab.id),
  async reveal(_, { tab }) {
    return (await kept(loginKey(tab.id)))?.password;
  },
  async connect({ status }, { tab }) {
    const login = await kept(loginKey(tab.id));
    if (login && status === "not_allowed") await askApp({ type: "find", url: login.url });
    else await askApp({ type: "open" });
  },
  async save({ username, replace }, { tab }) {
    const login = await kept(loginKey(tab.id));
    if (!login) return { status: "not_saved" };
    const { url, password } = login;
    const reply = await askApp({ type: "save", url, username: username ?? login.username, password, replace });
    if (reply.status === "saved") await forget(tab.id);
    return reply;
  },
  async never(_, { tab }) {
    const login = await kept(loginKey(tab.id));
    const reply = login && (await askApp({ type: "never_save", url: login.url }));
    if (reply?.status === "saved") await forget(tab.id);
    return reply;
  },
  async dismiss({ isSilenced }, { tab }) {
    const login = await kept(loginKey(tab.id));
    if (login && isSilenced) {
      const silenced = (await read(SILENCED)) ?? [];
      await chrome.storage.session.set({ [SILENCED]: [...silenced, siteOf(login.url)] });
    }
    await forget(tab.id);
  },
};

chrome.runtime.onMessage.addListener((message, sender, answer) => {
  const isOwnPage = sender.origin === new URL(chrome.runtime.getURL("")).origin;
  if (isOwnPage && !sender.tab && Object.hasOwn(FROM_POPUP, message.type)) {
    FROM_POPUP[message.type](message).catch(() => {});
    return false;
  }
  const actions = isOwnPage ? FROM_OFFER : FROM_WEBSITE;
  if (!sender.tab || sender.tab.incognito || !Object.hasOwn(actions, message.type)) return false;
  actions[message.type](message, sender).then(answer, () => answer());
  return true;
});

chrome.tabs.onRemoved.addListener(forget);
chrome.storage.local.onChanged.addListener(sync);
chrome.runtime.onInstalled.addListener(sync);
chrome.runtime.onStartup.addListener(sync);
chrome.permissions.onAdded.addListener(sync);
chrome.permissions.onRemoved.addListener(sync);
forgetLater();
