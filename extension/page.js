globalThis.passlocker = (() => {
  const TEXT_TYPES = ["text", "email", "tel", "number", "password"];
  const CODE = /otp|2fa|mfa|two.?factor|one.?time|verif\w*.?code|auth\w*.?code/i;
  const USERNAME = /user|login|e-?mail|account/i;
  const LOGIN_NAME = /user|login|identifier/i;
  const LOGIN_PAGE = /log-?in|sign-?in|auth|sso/i;
  const SIGNUP_PAGE = /sign-?up|regist|create-?account|new-?account|join/i;
  const CURRENT_PASSWORD = /current|old|existing|aktuell|alte/i;
  const FEWEST_DIGIT_BOXES = 4;
  const CARD = {
    card_number: ["cc-number", /card.?(number|num)|card.?no\b|cc.?(number|num)|credit.?card$|kartennummer/i],
    card_name: ["cc-name", /card.?holder|name.?on.?(the.?)?card|card.?name|cc.?name|karteninhaber/i],
    card_month: ["cc-exp-month", /(exp|valid)\w*.?(month|mm\b|mon\b)|(card|cc).?month|ablaufmonat/i],
    card_year: ["cc-exp-year", /(exp|valid)\w*.?(year|yy)|(card|cc).?year|ablaufjahr/i],
    card_expiry: ["cc-exp", /(card|cc).?exp|expir|exp.?date|valid.?(thru|until|to\b)|mm ?[/.-]? ?(yy|jj)|month.?year|ablaufdatum|g(ü|ue)ltig.?bis/i],
    card_code: ["cc-csc", /cvc|cvv|csc\b|(card|security|verification).?code|pr(ü|ue)f(nummer|ziffer)|sicherheitscode/i],
  };
  const MONTH_AND_YEAR = /mm ?[/.-]? ?(yy|jj)|month.{0,3}year|monat.{0,3}jahr/i;
  const NUMBER_BOXES = 4;
  const MONTHS = 12;
  const OTHER_CARD = /gift|loyal|member|bonus|voucher|insurance|(^|[^a-z])id.?card|geschenk|gutschein|kunden/i;
  const PAYMENT_FRAME = /js\.stripe|adyen|braintree|checkout\.com|mollie|worldpay|datatrans|saferpay|payment|credit.?card|card.?(number|field)/i;

  const SHARED_ENDING = /(^|\.)(ac|co|com|edu|go|gob|gov|gv|ltd|me|ne|net|nom|or|org|plc|sch)\.[a-z]{2}$/;

  const seenPasswords = new WeakSet();
  const purposes = (input) => input.autocomplete.toLowerCase().split(/\s+/);
  const has = (input, ...names) => names.some((name) => purposes(input).includes(name));
  const described = (input, pattern) =>
    [input.name, input.id, input.placeholder, input.ariaLabel].some((text) => pattern.test(text ?? ""));

  function allInputs(root) {
    return [...root.querySelectorAll("*")].flatMap((element) => [
      ...(element instanceof HTMLInputElement || element instanceof HTMLSelectElement ? [element] : []),
      ...(element.shadowRoot ? allInputs(element.shadowRoot) : []),
    ]);
  }

  function isVisible(element) {
    const { width, height } = element.getBoundingClientRect();
    return (
      width > 4 && height > 4 && element.checkVisibility({ opacityProperty: true, visibilityProperty: true })
    );
  }

  const isShown = (input) =>
    TEXT_TYPES.includes(input.type) &&
    !purposes(input).some((purpose) => purpose.startsWith("cc-")) &&
    isVisible(input);
  const isUsable = (input) => !input.disabled && !input.readOnly && isShown(input);

  function labelled(input, pattern) {
    const labels = [...(input.labels ?? [])].map((label) => label.textContent.trim());
    return described(input, pattern) || labels.some((text) => pattern.test(text));
  }

  function isWholeExpiry(input) {
    if (input instanceof HTMLSelectElement || [1, 2].includes(input.maxLength)) return false;
    const saysOnePart = described(input, CARD.card_month[1]) || described(input, CARD.card_year[1]);
    return described(input, MONTH_AND_YEAR) || (!saysOnePart && labelled(input, MONTH_AND_YEAR));
  }

  function numberBoxes(number, inputs) {
    const start = inputs.indexOf(number);
    const boxes = inputs.slice(start, start + NUMBER_BOXES);
    const isSplit =
      boxes.length === NUMBER_BOXES &&
      boxes.every(
        (input) =>
          input.maxLength === 4 &&
          input.form === number.form &&
          !labelled(input, CARD.card_code[1]) &&
          !labelled(input, CARD.card_expiry[1]),
      );
    return isSplit ? boxes : [number];
  }

  function findCard(all) {
    const usable = all.filter(
      (input) =>
        !input.disabled &&
        !input.readOnly &&
        (input instanceof HTMLSelectElement || [...TEXT_TYPES, "month"].includes(input.type)) &&
        isVisible(input),
    );
    const pick = (inputs, [purpose, pattern]) =>
      inputs.find((input) => has(input, purpose)) ??
      inputs.find((input) => !input.autocomplete.startsWith("cc-") && labelled(input, pattern));
    const isNumber = (input) => input instanceof HTMLInputElement && !labelled(input, OTHER_CARD);
    const number = pick(usable.filter(isNumber), CARD.card_number);
    if (!number) return {};
    const card = { card_number: number };
    const boxes = numberBoxes(number, usable);
    let others = usable.filter((input) => !boxes.includes(input) && input.form === number.form);
    for (const [name, wanted] of Object.entries(CARD)) {
      const isPart = name === "card_month" || name === "card_year";
      const fitting = isPart ? others.filter((input) => !isWholeExpiry(input)) : others;
      const input = card[name] ? undefined : pick(fitting, wanted);
      if (input) card[name] = input;
      others = others.filter((other) => other !== input);
    }
    const isSure = has(number, "cc-number") || Object.keys(card).some((name) => /month|year|expiry|code/.test(name));
    const logsIn = others.some((input) => input.type === "password");
    return isSure || !logsIn ? card : {};
  }

  function partsOf(card) {
    const parts = Object.keys(card).flatMap((name) => (name === "card_expiry" ? ["card_month", "card_year"] : [name]));
    return [...new Set(parts)];
  }

  function paysInOtherFrame() {
    return [...document.querySelectorAll("iframe")].some(
      (frame) => PAYMENT_FRAME.test([frame.src, frame.title, frame.name].join(" ")) && isVisible(frame),
    );
  }

  function isPassword(input) {
    if (input.type === "password") seenPasswords.add(input);
    return seenPasswords.has(input) || has(input, "current-password", "new-password");
  }

  function findCode(inputs) {
    const digits = inputs.filter((input) => input.maxLength === 1);
    if (digits.length >= FEWEST_DIGIT_BOXES) return digits;
    const field =
      inputs.find((input) => has(input, "one-time-code")) ??
      inputs.find((input) => described(input, CODE));
    return field ? [field] : [];
  }

  function newPasswordsOf(passwords) {
    const marked = passwords.filter((input) => has(input, "new-password"));
    if (marked.length > 0) return marked;
    const others = passwords.filter((input) => !has(input, "current-password"));
    if (others.length < passwords.length) return others;
    if (others.length === 1) return SIGNUP_PAGE.test(location.pathname) ? others : [];
    const asksForCurrent = others.length > 2 || described(others[0], CURRENT_PASSWORD);
    return asksForCurrent ? others.slice(1) : others;
  }

  function findNewPasswords(inputs) {
    const passwords = inputs.filter(isPassword).filter((input) => input.type === "password");
    return [...Map.groupBy(passwords, (input) => input.form).values()].flatMap(newPasswordsOf);
  }

  function findPassword(inputs, fresh) {
    const passwords = inputs.filter((input) => input.type === "password");
    const existing = passwords.filter((input) => !fresh.includes(input));
    return (
      existing.find((input) => has(input, "current-password")) ??
      existing[0] ??
      (passwords.length === 1 ? passwords[0] : undefined)
    );
  }

  function findUsername(inputs, password) {
    const texts = inputs.filter((input) => !["password", "number"].includes(input.type));
    if (!password) {
      return (
        texts.find((input) => has(input, "username")) ??
        texts.find((input) => has(input, "email") || input.type === "email") ??
        texts.find((input) => described(input, USERNAME))
      );
    }
    const before = texts.filter(
      (input) =>
        input.form === password.form &&
        input.compareDocumentPosition(password) & Node.DOCUMENT_POSITION_FOLLOWING,
    );
    return (
      before.find((input) => has(input, "username", "email")) ??
      before.find((input) => input.type === "email") ??
      before.at(-1)
    );
  }

  function find(all = allInputs(document)) {
    const card = Object.values(findCard(all));
    const inputs = all.filter((input) => isUsable(input) && !card.includes(input));
    const code = findCode(inputs);
    const others = inputs.filter((input) => !code.includes(input));
    const fresh = findNewPasswords(others);
    const password = findPassword(others, fresh);
    const username = findUsername(others, password);
    return { username: username ? [username] : [], password: password ? [password] : [], code, fresh };
  }

  function fillableFields() {
    const all = allInputs(document);
    const { username, password, code, fresh } = find(all);
    const { card_number: card } = findCard(all);
    const isLogin =
      password.length > 0 ||
      LOGIN_PAGE.test(location.hostname + location.pathname) ||
      username.some((input) => has(input, "username") || described(input, LOGIN_NAME));
    return [...new Set([...(isLogin ? username : []), ...password, ...fresh, ...code.slice(0, 1), ...(card ? [card] : [])])];
  }

  function offersFor(input) {
    const all = allInputs(document);
    const { fresh, ...login } = find(all);
    return {
      isNew: fresh.includes(input),
      isLogin: Object.values(login).flat().includes(input),
      isCard: findCard(all).card_number === input,
    };
  }

  function entered(form) {
    const inputs = allInputs(document);
    const card = Object.values(findCard(inputs));
    const all = inputs.filter((input) => input.value !== "" && !card.includes(input));
    const usable = all.filter(isUsable);
    const code = findCode(usable);
    const filled = usable.filter((input) => !code.includes(input) && (!form || input.form === form));
    const passwords = filled.filter(isPassword);
    const others = filled.filter((input) => !passwords.includes(input));
    const repeated = passwords.find((input, index) =>
      passwords.slice(index + 1).some(({ value }) => value === input.value),
    );
    const password = repeated ?? passwords.find((input) => has(input, "new-password")) ?? passwords.at(-1);
    const username = findUsername(others, password) ?? all.find((input) => has(input, "username"));
    return {
      username: username?.value.trim() ?? "",
      password: password?.value,
      isNew: password !== undefined && findNewPasswords(filled).includes(password),
    };
  }

  function asksForPassword() {
    return allInputs(document).some((input) => input.type === "password" && isShown(input));
  }

  function shareDomain(host, other) {
    const isAddress = /[\d\]]$/.test(host);
    const domain = host.split(".").slice(SHARED_ENDING.test(host) ? -3 : -2).join(".");
    return !isAddress && domain.includes(".") && `.${other}`.endsWith(`.${domain}`);
  }

  function isOwnFrame() {
    const top = [...location.ancestorOrigins].at(-1) ?? location.origin;
    if (top === location.origin) return true;
    if (!URL.canParse(top)) return false;
    const { protocol, hostname } = new URL(top);
    return protocol === "https:" && location.protocol === "https:" && shareDomain(location.hostname, hostname);
  }

  function flash(input) {
    input.animate({ boxShadow: "inset 0 0 0 100px #2f6be64d", offset: 0 }, { duration: 700, easing: "ease-out" });
  }

  function type(input, text) {
    input.focus();
    input.value = text;
    input.dispatchEvent(new InputEvent("input", { bubbles: true, composed: true, data: text }));
    input.dispatchEvent(new Event("change", { bubbles: true }));
    flash(input);
  }

  function optionFor(select, wanted, isMonth) {
    const options = [...select.options];
    const isWanted = (text) => Number.parseInt(text, 10) % 100 === wanted % 100;
    const shown = options.find(({ text }) => isWanted(text));
    if (shown) return shown;
    const isListOfNames = isMonth && [MONTHS, MONTHS + 1].includes(options.length);
    return isListOfNames ? options.at(wanted - 1 - MONTHS) : options.find(({ value }) => isWanted(value));
  }

  function choose(select, wanted, isMonth) {
    const option = optionFor(select, wanted, isMonth);
    if (!option) return;
    select.value = option.value;
    select.dispatchEvent(new Event("input", { bubbles: true, composed: true }));
    select.dispatchEvent(new Event("change", { bubbles: true }));
    flash(select);
  }

  function expiryFor({ type, placeholder, maxLength }, month, year) {
    if (type === "month") return `${year}-${month}`;
    const isLong = /yyyy|jjjj/i.test(placeholder) || (maxLength === 7 && !/yy|jj/i.test(placeholder));
    return `${month}${maxLength === 4 ? "" : "/"}${isLong ? year : year.slice(-2)}`;
  }

  function fillCard(values) {
    const { card_month: month, card_year: year } = values;
    const all = allInputs(document);
    for (const [name, input] of Object.entries(findCard(all))) {
      const value = name === "card_expiry" ? month && year && expiryFor(input, month, year) : values[name];
      if (!value) continue;
      const isShortYear = name === "card_year" && (input.maxLength === 2 || /^(yy|jj)$/i.test(input.placeholder));
      const boxes = name === "card_number" ? numberBoxes(input, all.filter(isVisible)) : [input];
      if (input instanceof HTMLSelectElement) choose(input, Number(value), name === "card_month");
      else if (boxes.length > 1) boxes.forEach((box, index) => type(box, value.slice(index * 4, index * 4 + 4)));
      else type(input, isShortYear ? value.slice(-2) : value);
    }
  }

  return {
    fillableFields,
    offersFor,
    entered,
    asksForPassword,
    isOwnFrame,
    look() {
      const all = allInputs(document);
      const found = find(all);
      const logins = Object.keys(found).filter((name) => found[name].length > 0);
      const limits = found.fresh.map((input) => input.maxLength).filter((limit) => limit > 0);
      return {
        origin: location.origin,
        isOwnFrame: isOwnFrame(),
        longest: limits.length > 0 ? Math.min(...limits) : undefined,
        fields: [...logins, ...partsOf(findCard(all))],
        paysInOtherFrame: paysInOtherFrame(),
      };
    },
    fill(values) {
      if (Object.keys(values).some((name) => name.startsWith("card_"))) {
        fillCard(values);
        return;
      }
      for (const [name, inputs] of Object.entries(find())) {
        const value = values[name];
        if (value === undefined) continue;
        const isSplit = name === "code" && inputs.length > 1;
        inputs.forEach((input, index) => type(input, isSplit ? (value[index] ?? "") : value));
      }
    },
  };
})();
