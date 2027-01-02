(() => {
  const CHECK_PAUSE = 500;
  const CHECKS_GONE = 3;
  const LONGEST_WATCH = 60_000;
  const LONGEST_LOAD = 3000;
  const AFTER_LOAD = 600;
  const BORDERS = 2;
  const SUBMITS = "button:not([type]), button[type=submit], input[type=submit], input[type=image]";
  const BUTTONS = `button, input[type=button], [role=button], a:not([href]), a[href^='#'], a[href^='javascript:'], ${SUBMITS}`;
  const OTHER_BUTTON = /cancel|close|back|show|hide|forgot|abbrechen|schlie(ß|ss)en|zur(ü|ue)ck|anzeigen|verbergen|vergessen/i;
  const STYLE = `
    iframe {
      box-sizing: border-box; position: fixed; top: 12px; right: 12px; width: 340px;
      max-width: calc(100vw - 24px); height: 0; border: 1px solid #8090a866; border-radius: 14px;
      background: #ffffff; color-scheme: normal; box-shadow: 0 12px 32px #00000040;
      opacity: 0; visibility: hidden; transform: translateY(-10px);
    }
    iframe.open { opacity: 1; visibility: visible; transform: none; }
    @media (prefers-color-scheme: dark) { iframe { background: #151a26; } }
    @media (prefers-reduced-motion: no-preference) {
      iframe { transition: opacity 140ms ease-in, transform 140ms ease-in, visibility 140ms; }
      iframe.open {
        transition: opacity 160ms ease-out, transform 220ms cubic-bezier(0.2, 0.9, 0.3, 1),
          height 170ms cubic-bezier(0.2, 0.9, 0.3, 1);
      }
    }`;

  if (globalThis.passlockerSaving || !globalThis.passlocker.isOwnFrame()) return;
  globalThis.passlockerSaving = true;

  const stop = new AbortController();
  let hasSubmitted = false;
  let watching;
  let host;
  let frame;

  function send(message) {
    if (chrome.runtime?.id) chrome.runtime.sendMessage(message).catch(() => {});
    else remove();
  }

  function watch() {
    const until = Date.now() + LONGEST_WATCH;
    let checksGone = 0;
    clearInterval(watching);
    watching = setInterval(() => {
      checksGone = globalThis.passlocker.asksForPassword() ? 0 : checksGone + 1;
      const isGone = checksGone === CHECKS_GONE;
      if (isGone || Date.now() > until) watching = clearInterval(watching);
      if (isGone) send({ type: "settled" });
    }, CHECK_PAUSE);
  }

  function leave() {
    if (watching && window !== window.top) send({ type: "left" });
  }

  function capture(form) {
    const { username, password, isNew } = globalThis.passlocker.entered(form);
    if (password) {
      hasSubmitted = true;
      send({ type: "submitted", username, password, isNew });
      watch();
    } else if (username) {
      send({ type: "named", username });
    }
  }

  function onClick(event) {
    const button = event.composedPath().find((element) => element.matches?.(BUTTONS));
    if (!event.isTrusted || !button) return;
    const form = button.form ?? button.closest("form");
    const isOther =
      (form?.querySelector(SUBMITS) && !button.matches(SUBMITS)) ||
      [button.textContent, button.ariaLabel, button.title].some((text) => OTHER_BUTTON.test(text ?? ""));
    if (!isOther) capture(form);
  }

  function onKey(event) {
    const input = event.composedPath()[0];
    if (event.isTrusted && event.key === "Enter" && input instanceof HTMLInputElement && !input.form) capture(null);
  }

  function closeOffer() {
    const closed = host;
    host = undefined;
    frame?.classList.remove("open");
    setTimeout(() => closed?.remove(), 200);
  }

  function openOffer() {
    host?.remove();
    host = document.createElement("div");
    host.style.cssText = "all: initial; position: fixed; inset: 0 0 auto auto; z-index: 2147483647;";
    const root = host.attachShadow({ mode: "closed" });
    const sheet = new CSSStyleSheet();
    sheet.replaceSync(STYLE);
    root.adoptedStyleSheets = [sheet];
    frame = document.createElement("iframe");
    frame.src = chrome.runtime.getURL("offer.html");
    frame.title = "PassLocker";
    root.append(frame);
    document.documentElement.append(host);
  }

  function remove() {
    stop.abort();
    clearInterval(watching);
    chrome.runtime?.onMessage?.removeListener(onMessage);
    closeOffer();
    globalThis.passlockerSaving = undefined;
  }

  function onMessage(message) {
    if (message.type === "remove" && message.id === "save-logins") {
      remove();
    } else if (message.type === "offer") {
      openOffer();
    } else if (message.type === "offer-size" && host) {
      frame.style.height = `${message.height + BORDERS}px`;
      frame.classList.add("open");
    } else if (message.type === "offer-close") {
      closeOffer();
    }
  }

  async function arrive() {
    const wait = (time) => new Promise((resolve) => setTimeout(resolve, time));
    const loaded = new Promise((resolve) => addEventListener("load", resolve, { once: true }));
    if (document.readyState !== "complete") await Promise.race([loaded, wait(LONGEST_LOAD)]);
    await wait(AFTER_LOAD);
    if (!stop.signal.aborted && !hasSubmitted) {
      send({ type: "arrived", asksForPassword: globalThis.passlocker.asksForPassword() });
    }
  }

  function on(name, listener) {
    addEventListener(name, listener, { capture: true, signal: stop.signal });
  }
  on("submit", (event) => {
    if (event.isTrusted) capture(event.target);
  });
  on("click", onClick);
  on("keydown", onKey);
  on("pagehide", leave);
  chrome.runtime.onMessage.addListener(onMessage);
  if (window === window.top) arrive();
})();
