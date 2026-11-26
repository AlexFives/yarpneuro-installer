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
const restoreButton = document.querySelector("#restore-button");
const selectionHint = document.querySelector("#selection-hint");
const status = document.querySelector("#status");
const results = document.querySelector("#results");
const confirmationDialog = document.querySelector("#confirmation-dialog");
const confirmationTitle = document.querySelector("#confirmation-title");
const confirmationMessage = document.querySelector("#confirmation-message");
const confirmButton = document.querySelector("#confirm-action");
const cancelButton = document.querySelector("#cancel-confirmation");

let isRunning = false;
let pendingAction = null;
let pendingKey = "";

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
  restoreButton.disabled = isRunning || count === 0;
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

function renderReport(report, action) {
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
  const operation = action === "restore" ? "Восстановление" : "Настройка";
  setStatus(
    hasFailure ? `${operation} завершилась с ошибкой.` : `${operation} завершена.`,
    hasFailure ? "error" : "success",
  );
}

function openConfirmation(action, key = "") {
  pendingAction = action;
  pendingKey = key;
  if (action === "configure") {
    confirmationTitle.textContent = "Настроить выбранные приложения?";
    confirmationMessage.textContent =
      "Текущая конфигурация будет перезаписана. Если сейчас нет подключения к YarpNeuro, установщик сохранит её дамп — его можно будет вернуть кнопкой «Вернуть конфигурацию». Готовы продолжить?";
  } else {
    confirmationTitle.textContent = "Вернуть предыдущую конфигурацию?";
    confirmationMessage.textContent =
      "Конфигурация YarpNeuro будет удалена для выбранных приложений, а на её место вернётся сохранённый дамп. Если копии нет, для приложения будет показана ошибка. Готовы продолжить?";
  }
  confirmationDialog.showModal();
}

async function runAction(action, key = "") {
  if (!window.__TAURI__?.core?.invoke) {
    apiKeyInput.value = "";
    setStatus("Не удалось подключиться к установщику. Перезапустите приложение.", "error");
    return;
  }

  isRunning = true;
  results.replaceChildren();
  setStatus(action === "restore" ? "Восстанавливаем конфигурацию…" : "Настраиваем выбранные приложения…");
  updateFormState();

  let submittedKey = key;
  try {
    const report = action === "restore"
      ? await window.__TAURI__.core.invoke("restore_configuration", {
        selection: selectedTargets(),
      })
      : await window.__TAURI__.core.invoke("configure_installer", {
        selection: selectedTargets(),
        key: submittedKey,
      });
    renderReport(report, action);
  } catch {
    const operation = action === "restore" ? "восстановить конфигурацию" : "выполнить настройку";
    setStatus(`Не удалось ${operation}. Закройте установщик и попробуйте снова.`, "error");
  } finally {
    submittedKey = "";
    apiKeyInput.value = "";
    isRunning = false;
    updateFormState();
  }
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

form.addEventListener("submit", (event) => {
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

  openConfirmation("configure", key);
});

restoreButton.addEventListener("click", () => {
  if (isRunning) return;
  if (selectionCount() === 0) {
    setStatus("Выберите хотя бы одно приложение.", "error");
    return;
  }
  openConfirmation("restore");
});

confirmButton.addEventListener("click", async () => {
  const action = pendingAction;
  const key = pendingKey;
  pendingAction = null;
  pendingKey = "";
  confirmationDialog.close();
  if (action) await runAction(action, key);
});

cancelButton.addEventListener("click", () => confirmationDialog.close());
confirmationDialog.addEventListener("close", () => {
  pendingAction = null;
  pendingKey = "";
});

updateFormState();
