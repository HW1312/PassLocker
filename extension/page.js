globalThis.passlocker = (() => {
  const TEXT_TYPES = ["text", "email", "tel", "number", "password"];
  const CODE = /otp|2fa|mfa|two.?factor|one.?time|verif\w*.?code|auth\w*.?code/i;
  const USERNAME = /user|login|e-?mail|account/i;
  const LOGIN_NAME = /user|login|identifier/i;
  const LOGIN_PAGE = /log-?in|sign-?in|auth|sso/i;
  const SIGNUP_PAGE = /sign-?up|regist|create-?account|new-?account|join/i;
  const CURRENT_PASSWORD = /current|old|existing|aktuell|alte/i;
  const FEWEST_DIGIT_BOXES = 4;

  const seenPasswords = new WeakSet();
  const purposes = (input) => input.autocomplete.toLowerCase().split(/\s+/);
  const has = (input, ...names) => names.some((name) => purposes(input).includes(name));
  const described = (input, pattern) =>
    [input.name, input.id, input.placeholder, input.ariaLabel].some((text) => pattern.test(text ?? ""));

  function allInputs(root) {
    return [...root.querySelectorAll("*")].flatMap((element) => [
      ...(element instanceof HTMLInputElement ? [element] : []),
      ...(element.shadowRoot ? allInputs(element.shadowRoot) : []),
    ]);
  }

  function isShown(input) {
    const { width, height } = input.getBoundingClientRect();
    return (
      TEXT_TYPES.includes(input.type) &&
      !purposes(input).some((purpose) => purpose.startsWith("cc-")) &&
      width > 4 &&
      height > 4 &&
      input.checkVisibility({ opacityProperty: true, visibilityProperty: true })
    );
  }

  const isUsable = (input) => !input.disabled && !input.readOnly && isShown(input);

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

  function find() {
    const inputs = allInputs(document).filter(isUsable);
    const code = findCode(inputs);
    const others = inputs.filter((input) => !code.includes(input));
    const fresh = findNewPasswords(others);
    const password = findPassword(others, fresh);
    const username = findUsername(others, password);
    return { username: username ? [username] : [], password: password ? [password] : [], code, fresh };
  }

  function loginFields() {
    const { username, password, code, fresh } = find();
    const isLogin =
      password.length > 0 ||
      LOGIN_PAGE.test(location.hostname + location.pathname) ||
      username.some((input) => has(input, "username") || described(input, LOGIN_NAME));
    return [...new Set([...(isLogin ? username : []), ...password, ...fresh, ...code.slice(0, 1)])];
  }

  function offersFor(input) {
    const { fresh, ...login } = find();
    return { isNew: fresh.includes(input), isLogin: Object.values(login).flat().includes(input) };
  }

  function entered(form) {
    const all = allInputs(document).filter((input) => input.value !== "");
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

  function isOwnFrame() {
    try {
      return window.top.location.origin === location.origin;
    } catch {
      return false;
    }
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

  return {
    loginFields,
    offersFor,
    entered,
    asksForPassword,
    isOwnFrame,
    look() {
      const found = find();
      const limits = found.fresh.map((input) => input.maxLength).filter((limit) => limit > 0);
      return {
        origin: location.origin,
        longest: limits.length > 0 ? Math.min(...limits) : undefined,
        fields: Object.keys(found).filter((name) => found[name].length > 0),
      };
    },
    fill(values) {
      for (const [name, inputs] of Object.entries(find())) {
        const value = values[name];
        if (value === undefined) continue;
        const isSplit = name === "code" && inputs.length > 1;
        inputs.forEach((input, index) => type(input, isSplit ? (value[index] ?? "") : value));
      }
    },
  };
})();
