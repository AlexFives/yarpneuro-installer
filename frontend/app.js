const screens = Object.fromEntries(["welcome", "key", "target", "checks", "working", "done"].map(name => [name, document.querySelector(`#${name}-screen`)]));
const keyInput = document.querySelector("#api-key");
const keyButton = document.querySelector("#validate-key");
const keyStatus = document.querySelector("#key-status");
const targetButton = document.querySelector("#target-continue");
const operationButton = document.querySelector("#run-operation");
const retryButton = document.querySelector("#retry-checks");
const checksList = document.querySelector("#checks-list");
const checksStatus = document.querySelector("#checks-status");
const confirmation = document.querySelector("#confirmation-dialog");
const errorDialog = document.querySelector("#error-dialog");
const launchOption = document.querySelector("#launch-option");
const launchCheckbox = document.querySelector("#launch-app");
const launchStatus = document.querySelector("#launch-status");

let mode = "install";
let selectedTarget = "";
let executable = "";
let checkingGeneration = 0;
let keyGeneration = 0;
let busy = false;
let operationPending = false;

function showScreen(name) {
  for (const [screenName, element] of Object.entries(screens)) element.hidden = screenName !== name;
  window.scrollTo(0, 0);
}

function invoke(command, args = {}) {
  if (!window.__TAURI__?.core?.invoke) return Promise.reject(new Error("Не удалось подключиться к установщику. Перезапустите приложение."));
  return window.__TAURI__.core.invoke(command, args);
}

function setKeyState() {
  keyButton.disabled = busy || keyInput.value.trim().length === 0;
  keyInput.disabled = busy;
  document.querySelector("#toggle-key").disabled = busy;
}

function selectMode(nextMode) {
  mode = nextMode;
  selectedTarget = "";
  executable = "";
  for (const input of document.querySelectorAll('input[name="target"]')) input.checked = false;
  targetButton.disabled = true;
  document.querySelector("#target-intro").textContent = mode === "restore"
    ? "Выберите приложение, для которого нужно вернуть предыдущие настройки."
    : "Выберите одно приложение для подключения к YarpNeuro.";
  showScreen("target");
}

function cancelKeyCheck() {
  keyGeneration++;
  busy = false;
  keyStatus.textContent = "";
  setKeyState();
}

function appendHelpLink(parent, link) {
  const anchor = document.createElement("a");
  anchor.href = link.url;
  anchor.textContent = link.label;
  anchor.addEventListener("click", event => {
    event.preventDefault();
    invoke("open_help_link", {url: link.url}).catch(() => {
      checksStatus.textContent = "Не удалось открыть ссылку. Скопируйте её адрес и откройте в браузере.";
    });
  });
  parent.append(anchor);
}

function renderCheck(item, state, result = {}) {
  const icon = item.querySelector(".check-icon");
  icon.className = `check-icon ${state}`;
  icon.replaceChildren();
  if (state === "running") {
    const spinner = document.createElement("span");
    spinner.className = "spinner";
    icon.append(spinner);
    icon.setAttribute("aria-label", "Проверка выполняется");
  } else {
    icon.textContent = state === "success" ? "✓" : state === "failure" ? "✕" : "·";
    icon.setAttribute("aria-label", state === "success" ? "Проверка пройдена" : state === "failure" ? "Проверка не пройдена" : "Ожидает проверки");
  }
  const detail = item.querySelector(".check-detail");
  detail.replaceChildren();
  if (result.message) {
    const message = document.createElement("p");
    message.textContent = result.message;
    detail.append(message);
  }
  if (result.solution) {
    const solution = document.createElement("p");
    solution.textContent = result.solution;
    detail.append(solution);
  }
  for (const link of result.links ?? []) appendHelpLink(detail, link);
  if (result.allowExecutable) {
    const field = document.createElement("div");
    field.className = "path-field";
    const label = document.createElement("label");
    const input = document.createElement("input");
    input.id = `executable-${item.dataset.id}`;
    input.className = "path-input";
    input.value = executable;
    input.placeholder = "Абсолютный путь к программе";
    label.htmlFor = input.id;
    label.textContent = "Путь к исполняемому файлу";
    const apply = document.createElement("button");
    apply.type = "button";
    apply.className = "secondary-button";
    apply.textContent = "Использовать путь";
    apply.addEventListener("click", () => { executable = input.value.trim(); startChecks(); });
    field.append(label, input, apply);
    detail.append(field);
  }
  if (result.allowClose) {
    const closeButton = document.createElement("button");
    closeButton.type = "button";
    closeButton.className = "secondary-button";
    closeButton.textContent = "Закрыть приложение";
    const closeStatus = document.createElement("p");
    closeStatus.className = "status";
    closeStatus.setAttribute("role", "status");
    closeButton.addEventListener("click", async () => {
      const generation = checkingGeneration;
      closeButton.disabled = true;
      closeStatus.classList.add("status--running");
      const spinner = document.createElement("span");
      spinner.className = "spinner";
      spinner.setAttribute("aria-hidden", "true");
      closeStatus.replaceChildren(spinner, document.createTextNode(" Закрываем приложение…"));
      try {
        await invoke("close_application", {target: selectedTarget});
        if (generation === checkingGeneration) await startChecks();
      } catch (error) {
        if (generation !== checkingGeneration) return;
        closeStatus.classList.remove("status--running");
        closeStatus.textContent = typeof error === "string" ? error : (error.message || "Не удалось закрыть приложение.");
        closeButton.disabled = false;
      }
    });
    detail.append(closeButton, closeStatus);
  }
}

async function startChecks() {
  const generation = ++checkingGeneration;
  operationButton.disabled = true;
  retryButton.hidden = true;
  checksStatus.textContent = "";
  checksList.replaceChildren();
  document.querySelector("#checks-title").textContent = mode === "restore" ? "Проверяем восстановление" : "Проверяем готовность";
  document.querySelector("#checks-intro").textContent = mode === "restore" ? "Проверим резервную копию и доступ к настройкам." : "Проверим приложение и условия для настройки.";
  operationButton.textContent = mode === "restore" ? "Восстановить конфигурацию" : "Установить конфигурацию";
  showScreen("checks");
  try {
    const specs = await invoke("list_checks", {target: selectedTarget, action: mode});
    if (generation !== checkingGeneration) return;
    const rows = specs.map(spec => {
      const item = document.createElement("li");
      item.className = "check-item";
      item.dataset.id = spec.id;
      const heading = document.createElement("div");
      heading.className = "check-heading";
      const icon = document.createElement("span");
      icon.className = "check-icon";
      const title = document.createElement("span");
      title.textContent = spec.title;
      const detail = document.createElement("div");
      detail.className = "check-detail";
      heading.append(icon, title);
      item.append(heading, detail);
      checksList.append(item);
      renderCheck(item, "pending");
      return item;
    });
    let failed = specs.length === 0;
    for (let index = 0; index < specs.length; index++) {
      if (generation !== checkingGeneration) return;
      renderCheck(rows[index], "running");
      let result;
      try {
        result = await invoke("run_check", {target: selectedTarget, action: mode, checkId: specs[index].id, key: mode === "install" && specs[index].id === "models" ? keyInput.value : null, executable: executable || null});
      } catch (error) {
        result = {success: false, message: typeof error === "string" ? error : "Не удалось выполнить проверку.", solution: "Повторите проверку или перезапустите установщик."};
      }
      if (generation !== checkingGeneration) return;
      renderCheck(rows[index], result.success ? "success" : "failure", result);
      failed ||= !result.success;
    }
    operationButton.disabled = failed;
    retryButton.hidden = !failed;
    if (specs.length === 0) checksStatus.textContent = "Не удалось получить список проверок. Повторите попытку.";
  } catch {
    if (generation !== checkingGeneration) return;
    checksStatus.textContent = "Не удалось запустить проверки. Перезапустите приложение или повторите попытку.";
    retryButton.hidden = false;
  }
}

document.querySelector("#start").addEventListener("click", () => showScreen("key"));
for (const button of document.querySelectorAll("[data-back]")) {
  button.addEventListener("click", () => {
    checkingGeneration++;
    if (!screens.key.hidden) cancelKeyCheck();
    if (button.dataset.back === "checks") startChecks();
    else showScreen(button.dataset.back);
  });
}
keyInput.addEventListener("input", () => { keyStatus.textContent = ""; setKeyState(); });
document.querySelector("#toggle-key").addEventListener("click", event => {
  const show = keyInput.type === "password";
  keyInput.type = show ? "text" : "password";
  event.currentTarget.textContent = show ? "Скрыть" : "Показать";
  event.currentTarget.setAttribute("aria-pressed", String(show));
});
document.querySelector("#key-form").addEventListener("submit", async event => {
  event.preventDefault();
  if (busy || !keyInput.value.trim()) return;
  if (keyInput.value.trim() !== keyInput.value || /[\u0000-\u001f\u007f]/.test(keyInput.value)) {
    keyStatus.textContent = "Введите ключ без пробелов в начале и конце и без переводов строк.";
    return;
  }
  busy = true;
  const generation = ++keyGeneration;
  setKeyState();
  keyStatus.textContent = "Проверяем ключ…";
  try {
    const result = await invoke("validate_api_key", {key: keyInput.value});
    if (generation !== keyGeneration) return;
    if (result.success) { keyStatus.textContent = ""; selectMode("install"); }
    else keyStatus.textContent = result.message;
  } catch {
    if (generation === keyGeneration) keyStatus.textContent = "Не удалось проверить ключ. Проверьте соединение и повторите попытку.";
  } finally { if (generation === keyGeneration) { busy = false; setKeyState(); } }
});
document.querySelector("#choose-restore").addEventListener("click", () => { cancelKeyCheck(); selectMode("restore"); });
for (const input of document.querySelectorAll('input[name="target"]')) input.addEventListener("change", () => {
  selectedTarget = input.value;
  executable = "";
  targetButton.disabled = false;
});
targetButton.addEventListener("click", () => { if (selectedTarget) startChecks(); });
retryButton.addEventListener("click", startChecks);
operationButton.addEventListener("click", () => {
  if (operationButton.disabled) return;
  document.querySelector("#confirmation-title").textContent = mode === "restore" ? "Восстановить конфигурацию?" : "Установить конфигурацию?";
  document.querySelector("#confirmation-message").textContent = mode === "restore"
    ? "Файлы будут возвращены к состоянию на момент резервного копирования. Изменения, внесённые после него, могут быть потеряны."
    : `Настройки выбранного приложения будут изменены. При первом подключении прежняя конфигурация сохраняется для восстановления.${selectedTarget === "codex" || selectedTarget === "codexCli" ? " ChatGPT Desktop и Codex CLI используют общие настройки; обычный Chat и облачный Work не переключаются." : ""}`;
  document.querySelector("#confirm-action").textContent = mode === "restore" ? "Восстановить" : "Установить";
  confirmation.showModal();
});
document.querySelector("#cancel-confirmation").addEventListener("click", () => confirmation.close());
document.querySelector("#working-back").addEventListener("click", () => {
  if (!operationPending) return;
  showScreen("checks");
  operationButton.disabled = true;
  retryButton.hidden = true;
  document.querySelector('#checks-screen [data-back]').disabled = true;
  const spinner = document.createElement("span");
  spinner.className = "spinner";
  spinner.setAttribute("aria-hidden", "true");
  checksStatus.classList.add("status--running");
  checksStatus.replaceChildren(spinner, document.createTextNode(mode === "restore" ? " Восстановление продолжается…" : " Установка продолжается…"));
});
document.querySelector("#confirm-action").addEventListener("click", async () => {
  confirmation.close();
  operationPending = true;
  document.querySelector("#working-title").textContent = mode === "restore" ? "Выполняется восстановление" : "Выполняется установка";
  showScreen("working");
  try {
    const command = mode === "restore" ? "restore_configuration" : "configure_installer";
    const args = {target: selectedTarget, executable: executable || null};
    if (mode === "install") args.key = keyInput.value;
    const report = await invoke(command, args);
    const failure = report.items?.find(item => !item.success);
    if (failure || !report.items?.length) throw new Error(failure?.message ?? "Установщик не вернул результат.");
    document.querySelector("#done-message").textContent = report.items[0].message;
    launchCheckbox.checked = false;
    launchCheckbox.disabled = false;
    launchOption.hidden = mode !== "install";
    launchStatus.replaceChildren();
    launchStatus.classList.remove("status--running");
    showScreen("done");
  } catch (error) {
    document.querySelector("#operation-error").textContent = typeof error === "string" ? error : (error.message || "Не удалось выполнить действие.");
    showScreen("checks");
    errorDialog.showModal();
  } finally {
    operationPending = false;
    document.querySelector('#checks-screen [data-back]').disabled = false;
    checksStatus.classList.remove("status--running");
    checksStatus.textContent = "";
  }
});
document.querySelector("#error-ok").addEventListener("click", () => { errorDialog.close(); startChecks(); });
errorDialog.addEventListener("cancel", event => event.preventDefault());
document.querySelector("#finish").addEventListener("click", async event => {
  const finishButton = event.currentTarget;
  if (mode === "install" && launchCheckbox.checked) {
    finishButton.disabled = true;
    launchCheckbox.disabled = true;
    launchStatus.classList.add("status--running");
    const spinner = document.createElement("span");
    spinner.className = "spinner";
    spinner.setAttribute("aria-hidden", "true");
    launchStatus.replaceChildren(spinner, document.createTextNode(" Запускаем приложение…"));
    try {
      await invoke("launch_application", {target: selectedTarget, executable: executable || null});
    } catch (error) {
      launchStatus.classList.remove("status--running");
      launchStatus.textContent = typeof error === "string" ? error : (error.message || "Не удалось запустить приложение.");
      launchCheckbox.disabled = false;
      finishButton.disabled = false;
      return;
    }
  }
  checkingGeneration++;
  keyInput.value = "";
  keyStatus.textContent = "";
  setKeyState();
  launchCheckbox.checked = false;
  launchCheckbox.disabled = false;
  launchStatus.replaceChildren();
  launchStatus.classList.remove("status--running");
  finishButton.disabled = false;
  showScreen("welcome");
});
setKeyState();
