(() => {
  const ICON = 22;
  const EDGE = 8;
  const GAP = 4;
  const BORDERS = 2;
  const NARROWEST_FIELD = 110;
  const MOST_SHIFTS = 3;
  const LIST_WIDTH = 264;
  const ONE_ROW = 42;
  const TALLEST_LIST = 262;
  const KEEP_READY = 30_000;
  const SCAN_PAUSE = 300;
  const SVG = "http://www.w3.org/2000/svg";
  const LOGO =
    "M6 1.5H12.4A7.8 7.8 0 0 1 12.4 17.1H9.6V20.5A2 2 0 0 1 7.6 22.5H6A2 2 0 0 1 4 20.5V3.5A2 2 0 0 1 6 1.5ZM11.12 9.98A2.7 2.7 0 1 1 13.68 9.98L14.7 13.5H10.1Z";
  const STYLE = `
    button {
      position: fixed; display: grid; place-items: center; width: ${ICON}px; height: ${ICON}px;
      margin: 0; padding: 0; border: 0; border-radius: 6px; background: #1c3158; cursor: pointer;
    }
    button:hover { background: #2f6be6; }
    svg { width: 14px; height: 14px; fill: #ffffff; fill-rule: evenodd; }
    iframe {
      box-sizing: border-box; position: fixed; width: ${LIST_WIDTH}px; height: ${ONE_ROW}px;
      border: 1px solid #8090a866; border-radius: 10px; background: #ffffff; color-scheme: normal;
      box-shadow: 0 8px 24px #00000033; opacity: 0; visibility: hidden; pointer-events: none;
      transform: translateY(-6px) scale(0.97); transform-origin: top right;
    }
    iframe.above { transform: translateY(6px) scale(0.97); transform-origin: bottom right; }
    iframe.open { opacity: 1; visibility: visible; pointer-events: auto; transform: none; }
    @media (prefers-color-scheme: dark) { iframe { background: #151a26; } }
    @media (prefers-reduced-motion: no-preference) {
      button { transition: background 120ms; }
      iframe { transition: opacity 110ms ease-in, transform 110ms ease-in, visibility 110ms; }
      iframe.open {
        transition: opacity 120ms ease-out, transform 170ms cubic-bezier(0.2, 0.9, 0.3, 1),
          height 170ms cubic-bezier(0.2, 0.9, 0.3, 1);
      }
    }`;

  function isOwnFrame() {
    try {
      return window.top.location.origin === location.origin;
    } catch {
      return false;
    }
  }
  if (globalThis.passlockerFields || !isOwnFrame()) return;
  globalThis.passlockerFields = true;

  const host = document.createElement("div");
  host.style.cssText = "all: initial; position: fixed; inset: 0 auto auto 0; z-index: 2147483647;";
  const root = host.attachShadow({ mode: "closed" });
  const sheet = new CSSStyleSheet();
  sheet.replaceSync(STYLE);
  root.adoptedStyleSheets = [sheet];

  const icons = new Map();
  const stop = new AbortController();
  let list;
  let scan;
  let moving;

  function tellList(type) {
    chrome.runtime.sendMessage({ type, list: list.id }).catch(() => {});
  }

  function discardList() {
    clearTimeout(list?.idle);
    list?.frame.remove();
    list = undefined;
  }

  function discardLater() {
    clearTimeout(list.idle);
    list.idle = setTimeout(discardList, KEEP_READY);
  }

  function prepareList() {
    if (list?.input) return;
    if (!list) {
      const id = crypto.getRandomValues(new Uint32Array(2)).join("-");
      const frame = document.createElement("iframe");
      frame.src = `${chrome.runtime.getURL("popup.html")}#${id}`;
      frame.title = "PassLocker";
      list = { id, frame, isReady: false };
      root.append(frame);
    }
    discardLater();
  }

  function closeList() {
    if (!list?.input) return;
    list.input = undefined;
    list.frame.classList.remove("open");
    list.frame.blur();
    if (chrome.runtime?.id) tellList("closed");
    discardLater();
  }

  function openList(input) {
    const wasOpen = list?.input === input;
    closeList();
    if (wasOpen || !chrome.runtime?.id) return;
    prepareList();
    clearTimeout(list.idle);
    list.input = input;
    list.height = ONE_ROW;
    placeList();
    list.frame.getBoundingClientRect();
    list.frame.classList.add("open");
    if (list.isReady) startList();
  }

  function startList() {
    list.frame.focus();
    tellList("open");
  }

  function placeList() {
    if (!list?.input) return;
    const { frame, input, height } = list;
    const field = input.getBoundingClientRect();
    const roomBelow = innerHeight - field.bottom - GAP;
    const isAbove = roomBelow < TALLEST_LIST && field.top > roomBelow;
    frame.classList.toggle("above", isAbove);
    frame.style.height = `${height}px`;
    frame.style.top = isAbove ? "auto" : `${field.bottom + GAP}px`;
    frame.style.bottom = isAbove ? `${innerHeight - field.top + GAP}px` : "auto";
    frame.style.left = `${Math.max(EDGE, Math.min(field.right, innerWidth - EDGE) - LIST_WIDTH)}px`;
  }

  function isFree(input, x, y) {
    const top = input.getRootNode().elementFromPoint(x, y);
    return !top || top === input || top === host || top.contains(input);
  }

  function placeIcon(input, icon) {
    const field = input.getBoundingClientRect();
    const y = field.top + field.height / 2;
    let x = field.right - EDGE - ICON / 2;
    for (let shifts = 0; shifts < MOST_SHIFTS && !isFree(input, x, y); shifts++) x -= ICON + EDGE;
    icon.style.left = `${x - ICON / 2}px`;
    icon.style.top = `${y - ICON / 2}px`;
  }

  function place() {
    icons.forEach((icon, input) => placeIcon(input, icon));
    placeList();
  }

  function createIcon(input) {
    const icon = document.createElement("button");
    icon.type = "button";
    icon.title = "Fill in with PassLocker";
    icon.tabIndex = -1;
    const svg = document.createElementNS(SVG, "svg");
    svg.setAttribute("viewBox", "0 0 24 24");
    const path = document.createElementNS(SVG, "path");
    path.setAttribute("d", LOGO);
    svg.append(path);
    icon.append(svg);
    icon.addEventListener("click", (event) => {
      if (event.isTrusted) openList(input);
    });
    root.append(icon);
    return icon;
  }

  function update() {
    clearTimeout(scan);
    scan = undefined;
    if (!chrome.runtime?.id) {
      remove();
      return;
    }
    const wanted = globalThis.passlocker
      .loginFields()
      .filter((input) => input.getBoundingClientRect().width >= NARROWEST_FIELD);
    for (const [input, icon] of icons) {
      if (!wanted.includes(input)) {
        icon.remove();
        icons.delete(input);
      }
    }
    for (const input of wanted) {
      if (!icons.has(input)) icons.set(input, createIcon(input));
    }
    if (list?.input && !icons.has(list.input)) closeList();
    const home = wanted[0]?.closest("dialog[open]") ?? document.documentElement;
    if (wanted.length === 0) {
      discardList();
      host.remove();
    } else if (host.parentNode !== home) {
      discardList();
      home.append(host);
    }
    place();
  }

  function remove() {
    stop.abort();
    changes.disconnect();
    clearTimeout(scan);
    chrome.runtime?.onMessage?.removeListener(onMessage);
    discardList();
    icons.clear();
    host.remove();
    globalThis.passlockerFields = undefined;
  }

  function onMessage(message) {
    if (message.type === "remove") {
      remove();
    } else if (!list || message.list !== list.id) {
      return;
    } else if (message.type === "ready") {
      list.isReady = true;
      if (list.input) startList();
    } else if (message.type === "close") {
      closeList();
    } else if (message.type === "size") {
      list.height = message.height + BORDERS;
      placeList();
    }
  }

  function prepareAt(event) {
    const target = event.composedPath()[0];
    if (event.isTrusted && chrome.runtime?.id && (event.target === host || icons.has(target))) prepareList();
  }

  const scanSoon = () => (scan ??= setTimeout(update, SCAN_PAUSE));
  const placeSoon = () =>
    (moving ??= requestAnimationFrame(() => {
      moving = undefined;
      place();
    }));
  const changes = new MutationObserver(scanSoon);
  changes.observe(document, {
    subtree: true,
    childList: true,
    attributes: true,
    attributeFilter: ["class", "style", "hidden", "type", "disabled", "readonly", "open"],
  });

  function on(name, listener, options) {
    addEventListener(name, listener, { capture: true, signal: stop.signal, ...options });
  }
  on("scroll", placeSoon, { passive: true });
  on("resize", placeSoon);
  on("DOMContentLoaded", update);
  on("load", scanSoon);
  on("focusin", scanSoon);
  on("focusin", prepareAt);
  on("pointerover", prepareAt, { passive: true });
  on("transitionend", scanSoon);
  on("pointerdown", (event) => {
    if (event.target !== host) closeList();
  });
  on("keydown", (event) => {
    if (event.key === "Escape") closeList();
  });
  chrome.runtime.onMessage.addListener(onMessage);

  update();
})();
