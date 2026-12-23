globalThis.passlocker = (() => {
  const TEXT_TYPES = ["text", "email", "tel", "number", "password"];
  const CODE = /otp|2fa|mfa|two.?factor|one.?time|verif\w*.?code|auth\w*.?code/i;
  const USERNAME = /user|login|e-?mail|account/i;
  const LOGIN_NAME = /user|login|identifier/i;
  const LOGIN_PAGE = /log-?in|sign-?in|auth|sso/i;
  const FEWEST_DIGIT_BOXES = 4;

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

  function isUsable(input) {
    const { width, height } = input.getBoundingClientRect();
    return (
      TEXT_TYPES.includes(input.type) &&
      !input.disabled &&
      !input.readOnly &&
      !purposes(input).some((purpose) => purpose.startsWith("cc-")) &&
      width > 4 &&
      height > 4 &&
      input.checkVisibility({ opacityProperty: true, visibilityProperty: true })
    );
  }

  function findCode(inputs) {
    const digits = inputs.filter((input) => input.maxLength === 1);
    if (digits.length >= FEWEST_DIGIT_BOXES) return digits;
    const field =
      inputs.find((input) => has(input, "one-time-code")) ??
      inputs.find((input) => described(input, CODE));
    return field ? [field] : [];
  }

  function findPassword(inputs) {
    const passwords = inputs.filter((input) => input.type === "password");
    const existing = passwords.filter((input) => !has(input, "new-password"));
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
    return before.find((input) => has(input, "username", "email")) ?? before.at(-1);
  }

  function find() {
    const inputs = allInputs(document).filter(isUsable);
    const code = findCode(inputs);
    const others = inputs.filter((input) => !code.includes(input));
    const password = findPassword(others);
    const username = findUsername(others, password);
    return { username: username ? [username] : [], password: password ? [password] : [], code };
  }

  function loginFields() {
    const { username, password, code } = find();
    const isLogin =
      password.length > 0 ||
      LOGIN_PAGE.test(location.hostname + location.pathname) ||
      username.some((input) => has(input, "username") || described(input, LOGIN_NAME));
    return [...(isLogin ? username : []), ...password, ...code.slice(0, 1)];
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
    look() {
      const found = find();
      return {
        origin: location.origin,
        fields: Object.keys(found).filter((name) => found[name].length > 0),
      };
    },
    fill(values) {
      for (const [name, inputs] of Object.entries(find())) {
        const value = values[name];
        if (value === undefined) continue;
        if (inputs.length > 1) {
          inputs.forEach((input, index) => type(input, value[index] ?? ""));
        } else if (inputs.length === 1) {
          type(inputs[0], value);
        }
      }
    },
  };
})();
