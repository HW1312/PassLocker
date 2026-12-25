export const VERSION = chrome.runtime.getManifest().version;
export const HOST = "com.hw1312.passlocker";
export const WEBSITES = { origins: ["https://*/*"] };
export const BROWSER_QUESTION = { permissions: ["privacy"] };
export const SAVING = { ...WEBSITES, permissions: ["privacy", "favicon"] };

export async function readSettings() {
  const seesWebsites = await chrome.permissions.contains(WEBSITES);
  const replacesQuestion = await chrome.permissions.contains(BROWSER_QUESTION);
  const { showInFields, offerToSave } = await chrome.storage.local.get({ showInFields: true, offerToSave: false });
  return {
    showInFields: seesWebsites && showInFields,
    offerToSave: seesWebsites && replacesQuestion && offerToSave,
  };
}

export async function replaceBrowserQuestion(isReplaced) {
  if (!(await chrome.permissions.contains(BROWSER_QUESTION))) return;
  const asksToSave = chrome.privacy.services.passwordSavingEnabled;
  if (isReplaced) await asksToSave.set({ value: false });
  else await asksToSave.clear({});
}
