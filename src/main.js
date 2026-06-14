const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;

let windowClassInput;
let windowSelect;
let refreshWindowsBtn;
let intervalInput;
let outputDirInput;
let selectDirBtn;
let hotkeySelect;
let toggleBtn;
let statusText;
let countText;
let logPanel;

let isCapturing = false;
let capturedCount = 0;

async function refreshWindows() {
  try {
    const windows = await invoke("get_active_windows");
    windowSelect.innerHTML = '<option value="">-- 请选择当前运行的窗口 --</option>';
    
    const seen = new Set();
    windows.forEach(win => {
      const display = `${win.title} [类名: ${win.class_name}]`;
      if (!seen.has(display)) {
        seen.add(display);
        const opt = document.createElement("option");
        opt.value = win.class_name;
        opt.textContent = display;
        windowSelect.appendChild(opt);
      }
    });
    addLog("已成功刷新当前活跃窗口列表", "system");
  } catch (err) {
    addLog(`获取窗口列表失败: ${err}`, "error");
  }
}

async function selectDir() {
  try {
    const dir = await invoke("select_output_dir");
    if (dir) {
      outputDirInput.value = dir;
      addLog(`已选择输出目录: ${dir}`, "success");
      await syncConfig();
    }
  } catch (err) {
    addLog(`选择目录失败: ${err}`, "error");
  }
}

async function syncConfig() {
  const className = windowClassInput.value.trim();
  const interval = parseInt(intervalInput.value, 10) || 1000;
  const outputDir = outputDirInput.value.trim();
  try {
    await invoke("update_config", {
      className,
      intervalMs: interval,
      outputDir
    });
  } catch (err) {
  }
}

async function toggleCapture() {
  if (isCapturing) {
    try {
      await invoke("stop_screenshot");
    } catch (err) {
      addLog(`停止截图失败: ${err}`, "error");
    }
  } else {
    const className = windowClassInput.value.trim();
    const interval = parseInt(intervalInput.value, 10);
    const outputDir = outputDirInput.value.trim();

    if (!className) {
      addLog("启动失败: 请输入或选择要绑定的窗口类名", "error");
      return;
    }
    if (isNaN(interval) || interval <= 0) {
      addLog("启动失败: 截图频率必须大于0毫秒", "error");
      return;
    }
    if (!outputDir) {
      addLog("启动失败: 请先选择保存目录", "error");
      return;
    }

    try {
      await invoke("start_screenshot", {
        className,
        intervalMs: interval,
        outputDir
      });
    } catch (err) {
      addLog(`启动截图失败: ${err}`, "error");
    }
  }
}

async function updateHotkey() {
  try {
    const val = parseInt(hotkeySelect.value, 10);
    await invoke("set_hotkey", { keyCode: val });
    const keyName = hotkeySelect.options[hotkeySelect.selectedIndex].text;
    updateButtonText();
    addLog(`全局快捷键已更新为: ${keyName}`, "system");
  } catch (err) {
    addLog(`配置快捷键失败: ${err}`, "error");
  }
}

function updateButtonText() {
  const keyName = hotkeySelect.options[hotkeySelect.selectedIndex].text;
  if (isCapturing) {
    toggleBtn.textContent = `停止自动截图 (${keyName})`;
  } else {
    toggleBtn.textContent = `开始自动截图 (${keyName})`;
  }
}

function addLog(message, type = "system") {
  const time = new Date().toLocaleTimeString();
  const entry = document.createElement("div");
  entry.className = `log-entry ${type}-log`;
  entry.textContent = `[${time}] ${message}`;
  logPanel.appendChild(entry);
  logPanel.scrollTop = logPanel.scrollHeight;
}

window.addEventListener("DOMContentLoaded", () => {
  windowClassInput = document.getElementById("window-class-input");
  windowSelect = document.getElementById("window-select");
  refreshWindowsBtn = document.getElementById("refresh-windows-btn");
  intervalInput = document.getElementById("interval-input");
  outputDirInput = document.getElementById("output-dir-input");
  selectDirBtn = document.getElementById("select-dir-btn");
  hotkeySelect = document.getElementById("hotkey-select");
  toggleBtn = document.getElementById("toggle-btn");
  statusText = document.getElementById("status-text");
  countText = document.getElementById("count-text");
  logPanel = document.getElementById("log-panel");

  refreshWindowsBtn.addEventListener("click", refreshWindows);
  selectDirBtn.addEventListener("click", selectDir);
  toggleBtn.addEventListener("click", toggleCapture);
  hotkeySelect.addEventListener("change", updateHotkey);

  windowSelect.addEventListener("change", async () => {
    if (windowSelect.value) {
      windowClassInput.value = windowSelect.value;
      await syncConfig();
    }
  });

  windowClassInput.addEventListener("input", syncConfig);
  intervalInput.addEventListener("input", syncConfig);

  listen("screenshot-state-changed", (event) => {
    isCapturing = event.payload;
    if (isCapturing) {
      statusText.textContent = "运行中";
      statusText.className = "status-running";
      toggleBtn.className = "stop-state";
      updateButtonText();
      addLog("自动截图捕获已启动", "success");
    } else {
      statusText.textContent = "已停止";
      statusText.className = "status-stopped";
      toggleBtn.className = "start-state";
      updateButtonText();
      addLog("自动截图捕获已停止", "system");
    }
  });

  listen("screenshot-saved", (event) => {
    capturedCount++;
    countText.textContent = capturedCount;
    const path = event.payload;
    const filename = path.substring(path.lastIndexOf('\\') + 1);
    addLog(`保存成功: ${filename}`, "success");
  });

  listen("screenshot-error", (event) => {
    addLog(`错误: ${event.payload}`, "error");
  });

  syncConfig();
  refreshWindows();
  updateHotkey();
});
