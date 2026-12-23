const WEBSITES = { origins: ["https://*/*"] };
const SCRIPT = {
  id: "login-fields",
  matches: WEBSITES.origins,
  js: ["page.js", "field.js"],
  allFrames: true,
  runAt: "document_start",
};

async function forEachTab(action) {
  const tabs = await chrome.tabs.query({});
  await Promise.allSettled(tabs.map(action));
}

async function sync() {
  const allowed = await chrome.permissions.contains(WEBSITES);
  const registered = await chrome.scripting.getRegisteredContentScripts({ ids: [SCRIPT.id] });
  if (allowed && registered.length === 0) {
    await chrome.scripting.registerContentScripts([SCRIPT]);
    await forEachTab((tab) =>
      chrome.scripting.executeScript({ target: { tabId: tab.id, allFrames: true }, files: SCRIPT.js }),
    );
  } else if (!allowed && registered.length > 0) {
    await chrome.scripting.unregisterContentScripts({ ids: [SCRIPT.id] });
    await forEachTab((tab) => chrome.tabs.sendMessage(tab.id, { type: "remove" }));
  }
}

chrome.runtime.onInstalled.addListener(sync);
chrome.runtime.onStartup.addListener(sync);
chrome.permissions.onAdded.addListener(sync);
chrome.permissions.onRemoved.addListener(sync);
