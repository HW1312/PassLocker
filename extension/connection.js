import { HOST, VERSION } from "./settings.js";

export function connectApp() {
  const unanswered = [];
  let port;

  function open() {
    port = chrome.runtime.connectNative(HOST);
    port.onMessage.addListener((reply) => unanswered.shift()?.resolve(reply));
    port.onDisconnect.addListener(() => {
      const error = new Error(chrome.runtime.lastError?.message ?? "The native messaging host is gone.");
      port = undefined;
      unanswered.splice(0).forEach(({ reject }) => reject(error));
    });
  }

  function ask(message) {
    if (!port) open();
    return new Promise((resolve, reject) => {
      unanswered.push({ resolve, reject });
      port.postMessage({ ...message, version: VERSION });
    });
  }

  return { open, ask, close: () => port?.disconnect() };
}
