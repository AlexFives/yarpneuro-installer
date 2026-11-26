const form = document.querySelector("#setup-form");
const targets = [
  ["chatgpt-desktop", "chatgptDesktop"],
  ["claude-desktop", "claudeDesktop"],
  ["codex-cli", "codexCli"],
  ["claude-code-cli", "claudeCodeCli"],
];
const apiKeyInput = document.querySelector("#api-key");
const toggleKeyButton = document.querySelector("#toggle-key");
const configureButton = document.querySelector("#configure-button");
const selectionHint = document.querySelector("#selection-hint");
const status = document.querySelector("#status");
const results = document.querySelector("#results");

let isRunning = false;

function selectedTargets() {
  return Object.fromEntries(
    targets.map(([id, name]) => [name, document.getElementById(id).checked]),
  );
}

function selectionCount() {
  return targets.reduce(
    (count, [id]) => count + Number(document.getElementById(id).checked),
    0,
  );
}

function updateFormState() {
  const count = selectionCount();
  configureButton.disabled = isRunning || count === 0;
  apiKeyInput.disabled = isRunning;
  toggleKeyButton.disabled = isRunning;

  for (const [id] of targets) {
    document.getElementById(id).disabled = isRunning;
  }

  selectionHint.textContent = count === 0
    ? "Выберите одно или несколько приложений."
    : `Выбрано приложений: ${count}.`;
}

function setStatus(message, kind = "") {
  status.textContent = message;
  status.className = kind ? `status status--${kind}` : "status";
}

function renderReport(report) {
  results.replaceChildren();

  for (const item of report.items ?? []) {
    const row = document.createElement("li");
    row.className = item.success
      ? "result-item"
      : "result-item result-item--error";
    row.textContent = `${item.target} — ${item.message}`;
    results.append(row);
  }

  if (results.childElementCount === 0) {
    setStatus("Установщик не вернул результат. Повторите попытку.", "error");
    return;
  }

  const hasFailure = (report.items ?? []).some((item) => !item.success);
  setStatus(
    hasFailure ? "Настройка завершилась с ошибкой." : "Настройка завершена.",
    hasFailure ? "error" : "success",
  );
}

for (const [id] of targets) {
  document.getElementById(id).addEventListener("change", updateFormState);
}

toggleKeyButton.addEventListener("click", () => {
  const showKey = apiKeyInput.type === "password";
  apiKeyInput.type = showKey ? "text" : "password";
  toggleKeyButton.textContent = showKey ? "Скрыть" : "Показать";
  toggleKeyButton.setAttribute("aria-pressed", String(showKey));
  apiKeyInput.focus();
});

form.addEventListener("submit", async (event) => {
  event.preventDefault();
  if (isRunning) return;

  const key = apiKeyInput.value;
  if (key.trim().length === 0 || key.trim() !== key) {
    setStatus("Введите ключ без пробелов в начале и конце.", "error");
    apiKeyInput.focus();
    return;
  }

  if (selectionCount() === 0) {
    setStatus("Выберите хотя бы одно приложение.", "error");
    return;
  }

  if (!window.__TAURI__?.core?.invoke) {
    apiKeyInput.value = "";
    setStatus("Не удалось подключиться к установщику. Перезапустите приложение.", "error");
    return;
  }

  isRunning = true;
  results.replaceChildren();
  setStatus("Настраиваем выбранные приложения…");
  updateFormState();

  let submittedKey = key;
  try {
    const report = await window.__TAURI__.core.invoke("configure_installer", {
      selection: selectedTargets(),
      key: submittedKey,
    });
    renderReport(report);
  } catch {
    setStatus("Не удалось выполнить настройку. Закройте установщик и попробуйте снова.", "error");
  } finally {
    submittedKey = "";
    apiKeyInput.value = "";
    isRunning = false;
    updateFormState();
  }
});

updateFormState();
