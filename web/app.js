(() => {
  "use strict";

  const TOKEN_KEY = "rustdeck_token";
  const $ = (selector, root = document) => root.querySelector(selector);

  let tokenResolver = null;

  function getToken() {
    return localStorage.getItem(TOKEN_KEY) || "";
  }

  function bindTokenDialog() {
    const form = $("#token-form");
    if (!form) return;
    form.addEventListener("submit", () => {
      const value = $("#token-input").value.trim();
      if (value) localStorage.setItem(TOKEN_KEY, value);
      if (tokenResolver) {
        const resolve = tokenResolver;
        tokenResolver = null;
        resolve();
      }
    });
    const dialog = $("#token-dialog");
    if (dialog) {
      dialog.addEventListener("cancel", () => {
        if (tokenResolver) {
          const resolve = tokenResolver;
          tokenResolver = null;
          resolve();
        }
      });
    }
  }

  function askToken() {
    return new Promise((resolve) => {
      const dialog = $("#token-dialog");
      if (!dialog) {
        resolve();
        return;
      }
      tokenResolver = resolve;
      if (!dialog.open) dialog.showModal();
    });
  }

  async function api(path, options = {}) {
    const headers = new Headers(options.headers || {});
    if (options.body && !headers.has("Content-Type")) {
      headers.set("Content-Type", "application/json");
    }
    const token = getToken();
    if (token) headers.set("Authorization", `Bearer ${token}`);

    const response = await fetch(path, { ...options, headers });

    if (response.status === 401) {
      const previous = token;
      await askToken();
      if (getToken() === previous) throw new Error("未授权：token 无效或为空");
      return api(path, options);
    }
    if (!response.ok) {
      const data = await response.json().catch(() => ({}));
      throw new Error(data.error || `请求失败（${response.status}）`);
    }
    if (response.status === 204) return null;
    return response.json();
  }

  let toastTimer = null;
  function toast(message, isError = false) {
    const el = $("#toast");
    if (!el) return;
    el.textContent = message;
    el.classList.toggle("error", isError);
    el.classList.add("show");
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => el.classList.remove("show"), 2400);
  }

  // 点击成功后短暂高亮按钮，给用户“已生效”的即时反馈
  function flashButton(el) {
    if (!el) return;
    el.classList.remove("is-success");
    void el.offsetWidth; // 触发重排以重启动画
    el.classList.add("is-success");
    setTimeout(() => el.classList.remove("is-success"), 900);
  }

  function actionSupported(action, capabilities) {
    if (!capabilities) return true;
    switch (action.type) {
      case "volume_set":
      case "volume_change":
      case "volume_mute_toggle":
        return capabilities.master_volume;
      case "media":
        return capabilities.media;
      case "launch_app":
        return capabilities.app_launch;
      case "send_key":
        return capabilities.keyboard;
      case "pointer_click":
        return capabilities.pointer;
      default:
        return true;
    }
  }

  // ---------- 控制面板 ----------

  async function initPanel() {
    bindTokenDialog();

    const capabilities = await api("/api/capabilities");
    const platformLabel = $("#platform-label");
    if (platformLabel) platformLabel.textContent = capabilities.platform;

    if (capabilities.auth_required && !getToken()) await askToken();

    const state = {
      capabilities,
      status: await api("/api/status"),
      config: await api("/api/config"),
      obsState: null,
      buttonEls: [],
      dragging: false,
      widgetEditing: false,
      selectedButtonId: null,
      widgetPress: null,
      widgetPressTimer: null,
      widgetDragTargetId: null,
      widgetDraftColor: "",
      suppressClickUntil: 0,
    };

    document.title = `${state.config.ui.title} · RustDeck`;
    bindWidgetInteractions(state);
    renderStatus(state);
    renderButtons(state);
    bindRemoteControls(state, capabilities);
    startObsPolling(state);
    bindSlider(state);
    connectWs(state);
  }

  function renderStatus(state) {
    const status = state.status;
    if (!status) return;
    $("#volume-value").textContent = `${status.master_volume}%`;
    $("#mute-icon").textContent = status.muted
      ? "🔇"
      : status.master_volume === 0
        ? "🔈"
        : "🔊";
    document.body.classList.toggle("is-muted", status.muted);
    const muteButton = $("#volume-mute");
    if (muteButton) {
      muteButton.textContent = status.muted ? "已静音" : "静音";
      muteButton.classList.toggle("is-on", status.muted);
      muteButton.setAttribute("aria-pressed", String(status.muted));
    }

    const nowPlaying = status.now_playing;
    $("#now-playing").textContent = nowPlaying
      ? `${nowPlaying.playing ? "▶" : "⏸"} ${nowPlaying.title} — ${nowPlaying.artist}`
      : "—";

    if (!state.dragging) $("#volume-slider").value = String(status.master_volume);
    applyButtonStates(state);
  }

  function renderButtons(state) {
    const grid = $("#button-grid");
    grid.innerHTML = "";
    state.buttonEls = [];
    const obsEnabled = Boolean(state.config.obs && state.config.obs.enabled);
    for (const button of state.config.buttons) {
      // 设置页隐藏的按钮只保留配置，不渲染到面板
      if (button.visible === false) continue;
      // OBS 相关插件按钮仅在启用 OBS 时显示，避免误操作
      if (isObsButton(button) && !obsEnabled) continue;
      const el = document.createElement("button");
      el.type = "button";
      el.className = "control-button";
      el.classList.add(`size-${button.size || "medium"}`);
      if (button.color) {
        el.style.setProperty("--btn-color", button.color);
      }
      if (!actionSupported(button.action, state.capabilities)) {
        el.disabled = true;
        el.title = "当前平台不支持";
      }
      const icon = document.createElement("span");
      icon.className = "control-icon";
      icon.textContent = button.icon || "•";
      const label = document.createElement("span");
      label.className = "control-label";
      label.textContent = button.label || button.id;
      el.append(icon, label);
      el.addEventListener("click", (event) => {
        // 编辑模式下点击只切换选中目标，不触发动作
        if (state.widgetEditing) {
          event.preventDefault();
          selectWidgetButton(state, button.id);
          return;
        }
        // 长按/拖动结束后浏览器仍可能补发 click，这里直接吞掉
        if (Date.now() < (state.suppressClickUntil || 0)) {
          event.preventDefault();
          return;
        }
        runAction(button.action, state, el);
      });
      el.addEventListener("pointerdown", (event) =>
        handleWidgetPointerDown(state, button, el, event),
      );

      // 拖动排序：拖动按钮到目标位置，松手后自动保存顺序
      el.draggable = true;
      el.dataset.buttonId = button.id;
      el.addEventListener("dragstart", (event) => {
        // 编辑模式下交给指针拖拽，禁用原生拖放避免冲突
        if (state.widgetEditing) {
          event.preventDefault();
          return;
        }
        clearWidgetPressTimer(state);
        state.widgetPress = null;
        state.draggingId = button.id;
        el.classList.add("dragging");
        event.dataTransfer.effectAllowed = "move";
        event.dataTransfer.setData("text/plain", button.id);
      });
      el.addEventListener("dragend", () => {
        state.draggingId = null;
        el.classList.remove("dragging");
        document
          .querySelectorAll(".control-button.drop-target")
          .forEach((node) => node.classList.remove("drop-target"));
      });
      el.addEventListener("dragover", (event) => {
        if (state.draggingId && state.draggingId !== button.id) {
          event.preventDefault();
          event.dataTransfer.dropEffect = "move";
          el.classList.add("drop-target");
        }
      });
      el.addEventListener("dragleave", () => el.classList.remove("drop-target"));
      el.addEventListener("drop", async (event) => {
        event.preventDefault();
        el.classList.remove("drop-target");
        const fromId = state.draggingId;
        state.draggingId = null;
        if (!fromId || fromId === button.id) return;
        await moveButton(state, fromId, button.id);
      });

      state.buttonEls.push({ el, button });
      grid.append(el);
    }
    applyWidgetState(state);
    applyButtonStates(state);
  }

  function isObsButton(button) {
    return (
      button.action &&
      button.action.type === "plugin" &&
      button.action.plugin_id === "obs"
    );
  }

  // 根据实时状态给按钮加常驻状态指示（静音 / 推流 / 录制 / 麦克风 / 摄像头等）
  function applyButtonStates(state) {
    if (!state.buttonEls) return;
    for (const { el, button } of state.buttonEls) {
      const action = button.action;
      if (action.type === "volume_mute_toggle") {
        const muted = Boolean(state.status && state.status.muted);
        el.classList.toggle("is-on", muted);
        setButtonStatus(el, muted ? "已静音" : "未静音", muted);
      } else if (isObsButton(button)) {
        const status = obsButtonState(action.entry, state.obsState);
        if (!status) {
          el.classList.remove("is-on");
          setButtonStatus(el, "", false);
          continue;
        }
        el.classList.toggle("is-on", status.active);
        setButtonStatus(el, status.text, status.active);
      }
    }
  }

  function setButtonStatus(el, text, on) {
    let status = el.querySelector(".control-state");
    if (!text) {
      if (status) status.remove();
      return;
    }
    if (!status) {
      status = document.createElement("span");
      status.className = "control-state";
      el.append(status);
    }
    status.textContent = text;
    status.classList.toggle("on", Boolean(on));
  }

  function obsButtonState(entry, obsState) {
    if (!obsState || !obsState.available) return null;
    switch (entry) {
      case "start_stream":
      case "stop_stream":
        return { active: obsState.streaming, text: obsState.streaming ? "推流中" : "未推流" };
      case "start_record":
      case "stop_record":
        return { active: obsState.recording, text: obsState.recording ? "录制中" : "未录制" };
      case "start_replay":
      case "stop_replay":
      case "save_replay":
        return { active: obsState.replay, text: obsState.replay ? "回放缓存开" : "回放缓存关" };
      case "toggle_mic":
      case "mic_on":
      case "mic_off":
        if (obsState.mic_muted == null) return null;
        return { active: obsState.mic_muted, text: obsState.mic_muted ? "已静音" : "麦克风开" };
      case "toggle_webcam":
        if (obsState.webcam_visible == null) return null;
        return {
          active: obsState.webcam_visible,
          text: obsState.webcam_visible ? "摄像头开" : "摄像头关",
        };
      case "scene_main":
        if (!obsState.scene) return null;
        return { active: false, text: `当前：${obsState.scene}` };
      default:
        return null;
    }
  }

  async function refreshObsState(state) {
    if (!state.config.obs || !state.config.obs.enabled) {
      state.obsState = null;
      applyButtonStates(state);
      return;
    }
    try {
      state.obsState = await api("/api/obs/state");
    } catch {
      state.obsState = null;
    }
    applyButtonStates(state);
  }

  function startObsPolling(state) {
    if (state.obsTimer) return;
    refreshObsState(state);
    state.obsTimer = setInterval(() => {
      if (state.config.obs && state.config.obs.enabled) refreshObsState(state);
    }, 3000);
  }

  // 将按钮从 fromId 移动到 toId 的位置，并持久化到配置
  async function moveButton(state, fromId, toId) {
    const list = state.config.buttons;
    const from = list.findIndex((item) => item.id === fromId);
    const to = list.findIndex((item) => item.id === toId);
    if (from < 0 || to < 0 || from === to) return;
    const [moved] = list.splice(from, 1);
    list.splice(to, 0, moved);
    renderButtons(state);
    await saveButtons(state, { silent: true });
  }

  // 保存按钮配置；沿用设置页的完整配置结构，避免覆盖 OBS 密码等字段
  async function saveButtons(state, options = {}) {
    const obs = state.config.obs || {};
    state.suppressConfigToastUntil = Date.now() + 1500;
    try {
      await api("/api/config", {
        method: "POST",
        body: JSON.stringify({
          server: {
            bind: state.config.server.bind,
            port: state.config.server.port,
          },
          ui: state.config.ui,
          input: {
            trackpad: !(
              state.config.input && state.config.input.trackpad === false
            ),
            remote_text: !(
              state.config.input && state.config.input.remote_text === false
            ),
          },
          obs: {
            enabled: Boolean(obs.enabled),
            host: obs.host || "127.0.0.1",
            port: obs.port || 4455,
          },
          buttons: state.config.buttons,
        }),
      });
      if (!options.silent) toast("已保存");
      return true;
    } catch (error) {
      toast(error.message, true);
      try {
        state.config = await api("/api/config");
        renderButtons(state);
      } catch {
        // 忽略回滚失败
      }
      return false;
    }
  }

  // ---------- 按钮小组件：长按编辑、拖动排序、缩放与删除 ----------

  const LONG_PRESS_MS = 450;
  const LONG_PRESS_MOVE_PX = 10;
  const DRAG_START_PX = 6;

  function bindWidgetInteractions(state) {
    document.addEventListener("pointermove", (event) =>
      onWidgetPointerMove(state, event),
    );
    document.addEventListener("pointerup", (event) =>
      onWidgetPointerEnd(state, event),
    );
    document.addEventListener("pointercancel", (event) =>
      onWidgetPointerEnd(state, event),
    );
    // 点击编辑区域外退出编辑模式
    document.addEventListener(
      "pointerdown",
      (event) => {
        if (!state.widgetEditing) return;
        if (!(event.target instanceof Element)) return;
        if (
          event.target.closest(
            "#widget-toolbar, #widget-dialog, .control-button",
          )
        ) {
          return;
        }
        exitWidgetEditing(state);
      },
      true,
    );
    document.addEventListener("keydown", (event) => {
      if (event.key !== "Escape" || !state.widgetEditing) return;
      const dialog = $("#widget-dialog");
      if (dialog && dialog.open) return;
      exitWidgetEditing(state);
    });

    const toolbar = $("#widget-toolbar");
    if (toolbar) {
      toolbar.querySelectorAll("[data-size]").forEach((btn) => {
        btn.addEventListener("click", () =>
          setWidgetSize(state, btn.dataset.size),
        );
      });
      $("#widget-done")?.addEventListener("click", () =>
        exitWidgetEditing(state),
      );
      $("#widget-delete")?.addEventListener("click", () =>
        deleteWidgetButton(state),
      );
      $("#widget-edit")?.addEventListener("click", () =>
        openWidgetDialog(state),
      );
    }

    $("#widget-color")?.addEventListener("input", (event) => {
      state.widgetDraftColor = event.target.value;
      syncWidgetColorField(state);
    });
    $("#widget-color-reset")?.addEventListener("click", () => {
      state.widgetDraftColor = "";
      syncWidgetColorField(state);
    });

    const dialog = $("#widget-dialog");
    dialog?.addEventListener("close", () => {
      if (dialog.returnValue !== "ok") return;
      const button = selectedWidgetButton(state);
      if (!button) return;
      button.label = $("#widget-label").value.trim() || button.label;
      button.icon = $("#widget-icon").value;
      button.color = state.widgetDraftColor;
      renderButtons(state);
      saveButtons(state, { silent: true });
    });
  }

  function selectedWidgetButton(state) {
    if (!state.selectedButtonId) return null;
    return (
      state.config.buttons.find(
        (item) => item.id === state.selectedButtonId,
      ) || null
    );
  }

  function selectWidgetButton(state, id) {
    state.selectedButtonId = id;
    applyWidgetState(state);
  }

  function enterWidgetEditing(state, id) {
    state.widgetEditing = true;
    state.selectedButtonId = id;
    applyWidgetState(state);
  }

  function exitWidgetEditing(state) {
    state.widgetEditing = false;
    state.selectedButtonId = null;
    state.widgetDragTargetId = null;
    applyWidgetState(state);
  }

  function applyWidgetState(state) {
    const editing = Boolean(state.widgetEditing);
    const grid = $("#button-grid");
    if (grid) grid.classList.toggle("widget-editing", editing);
    for (const { el, button } of state.buttonEls || []) {
      el.classList.toggle(
        "widget-selected",
        editing && button.id === state.selectedButtonId,
      );
      // 编辑模式下由指针拖拽接管排序
      el.draggable = !editing;
    }

    const toolbar = $("#widget-toolbar");
    if (toolbar) toolbar.hidden = !editing;
    const button = selectedWidgetButton(state);
    if (toolbar && button) {
      toolbar.querySelectorAll("[data-size]").forEach((btn) => {
        btn.classList.toggle(
          "active",
          (button.size || "medium") === btn.dataset.size,
        );
      });
    }

    const hint = $("#widget-hint");
    if (hint) {
      hint.textContent = editing
        ? "拖动按钮排序 · 调整大小 · 完成后退出"
        : "长按按钮可拖动排序、调整大小或删除";
    }
  }

  function handleWidgetPointerDown(state, button, el, event) {
    if (event.pointerType === "mouse" && event.button !== 0) return;
    if (event.isPrimary === false) return;
    clearWidgetPressTimer(state);
    const press = {
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      buttonId: button.id,
      el,
      longPressed: Boolean(state.widgetEditing),
      dragStarted: false,
    };
    state.widgetPress = press;

    if (state.widgetEditing) {
      selectWidgetButton(state, button.id);
      return;
    }

    state.widgetPressTimer = setTimeout(() => {
      state.widgetPressTimer = null;
      if (state.widgetPress !== press) return;
      press.longPressed = true;
      state.suppressClickUntil = Date.now() + 700;
      enterWidgetEditing(state, button.id);
      if (navigator.vibrate) navigator.vibrate(10);
    }, LONG_PRESS_MS);
  }

  function clearWidgetPressTimer(state) {
    if (state.widgetPressTimer) {
      clearTimeout(state.widgetPressTimer);
      state.widgetPressTimer = null;
    }
  }

  function onWidgetPointerMove(state, event) {
    const press = state.widgetPress;
    if (!press || event.pointerId !== press.pointerId) return;
    const dx = event.clientX - press.startX;
    const dy = event.clientY - press.startY;

    if (!press.longPressed) {
      // 长按未触发前移动视为滚动或原生拖拽
      if (Math.hypot(dx, dy) > LONG_PRESS_MOVE_PX) {
        clearWidgetPressTimer(state);
        state.widgetPress = null;
      }
      return;
    }
    if (!state.widgetEditing) return;

    if (!press.dragStarted) {
      if (Math.hypot(dx, dy) < DRAG_START_PX) return;
      press.dragStarted = true;
      state.suppressClickUntil = Date.now() + 700;
      press.el.classList.add("dragging");
    }
    if (event.cancelable) event.preventDefault();

    const point = document.elementFromPoint(event.clientX, event.clientY);
    const targetEl =
      point && point.closest ? point.closest(".control-button") : null;
    const targetId = targetEl ? targetEl.dataset.buttonId : null;
    const nextTarget =
      targetId && targetId !== press.buttonId ? targetId : null;
    if (nextTarget === state.widgetDragTargetId) return;

    document
      .querySelectorAll(".control-button.drop-target")
      .forEach((node) => node.classList.remove("drop-target"));
    state.widgetDragTargetId = nextTarget;
    if (nextTarget) {
      const entry = state.buttonEls.find(
        (item) => item.button.id === nextTarget,
      );
      if (entry) entry.el.classList.add("drop-target");
    }
  }

  async function onWidgetPointerEnd(state, event) {
    const press = state.widgetPress;
    if (!press || event.pointerId !== press.pointerId) return;
    clearWidgetPressTimer(state);

    const targetId = state.widgetDragTargetId;
    const dragged = press.dragStarted;
    press.el.classList.remove("dragging");
    document
      .querySelectorAll(".control-button.drop-target")
      .forEach((node) => node.classList.remove("drop-target"));
    state.widgetPress = null;
    state.widgetDragTargetId = null;

    if (dragged && targetId && targetId !== press.buttonId) {
      state.suppressClickUntil = Date.now() + 700;
      await moveButton(state, press.buttonId, targetId);
    }
  }

  function setWidgetSize(state, size) {
    const button = selectedWidgetButton(state);
    if (!button || !size) return;
    if ((button.size || "medium") === size) return;
    button.size = size;
    renderButtons(state);
    saveButtons(state, { silent: true });
  }

  function syncWidgetColorField(state) {
    const input = $("#widget-color");
    const value = $("#widget-color-value");
    const field = $("#widget-color-field");
    if (!input || !value || !field) return;
    const color = state.widgetDraftColor || "";
    input.value = color || "#4f9cf9";
    value.textContent = color || "默认配色";
    field.classList.toggle("is-default", !color);
  }

  function openWidgetDialog(state) {
    const button = selectedWidgetButton(state);
    const dialog = $("#widget-dialog");
    if (!button || !dialog) return;
    $("#widget-label").value = button.label || "";
    $("#widget-icon").value = button.icon || "";
    state.widgetDraftColor = button.color || "";
    syncWidgetColorField(state);
    if (!dialog.open) dialog.showModal();
  }

  async function deleteWidgetButton(state) {
    const button = selectedWidgetButton(state);
    if (!button) return;
    const name = button.label || button.id;
    if (!window.confirm(`删除按钮「${name}」？`)) return;
    state.config.buttons = state.config.buttons.filter(
      (item) => item.id !== button.id,
    );
    state.widgetEditing = false;
    state.selectedButtonId = null;
    renderButtons(state);
    const saved = await saveButtons(state, { silent: true });
    if (saved) toast("已删除按钮");
  }

  // 根据设置与平台能力决定触控板、远程输入的显示
  function applyInputVisibility(state) {
    const section = $("#trackpad-section");
    const controls = $("#trackpad-controls");
    const form = $("#remote-input-form");
    const input = state.config.input || {};
    const pointer = !state.capabilities || state.capabilities.pointer !== false;
    const keyboard = !state.capabilities || state.capabilities.keyboard !== false;
    const trackpadOn = input.trackpad !== false && pointer;
    const remoteOn = input.remote_text !== false && keyboard;
    if (controls) controls.hidden = !trackpadOn;
    if (form) form.hidden = !remoteOn;
    if (section) section.hidden = !trackpadOn && !remoteOn;
  }

  // 触控板与远程文本输入
  function bindRemoteControls(state, capabilities) {
    const section = $("#trackpad-section");
    if (!section) return;
    applyInputVisibility(state);
    if (!capabilities.pointer && !capabilities.keyboard) return;

    let lastErrorAt = 0;
    const post = async (path, body) => {
      try {
        await api(path, { method: "POST", body: JSON.stringify(body) });
      } catch (error) {
        // 权限缺失时拖动会频繁失败，限制提示频率避免刷屏
        const now = Date.now();
        if (now - lastErrorAt > 2000) {
          lastErrorAt = now;
          toast(error.message, true);
        }
      }
    };

    const trackpad = $("#trackpad");
    let dragging = false;
    let lastX = 0;
    let lastY = 0;
    let moved = 0;
    let startedAt = 0;
    let pendingX = 0;
    let pendingY = 0;
    let flushTimer = null;

    const scheduleFlush = () => {
      if (flushTimer) return;
      flushTimer = setTimeout(async () => {
        flushTimer = null;
        const dx = Math.round(pendingX);
        const dy = Math.round(pendingY);
        if (dx === 0 && dy === 0) return;
        pendingX -= dx;
        pendingY -= dy;
        await post("/api/pointer/move", { dx, dy });
        if (pendingX !== 0 || pendingY !== 0) scheduleFlush();
      }, 16);
    };

    trackpad.addEventListener("pointerdown", (event) => {
      dragging = true;
      moved = 0;
      startedAt = Date.now();
      lastX = event.clientX;
      lastY = event.clientY;
      trackpad.setPointerCapture(event.pointerId);
    });

    trackpad.addEventListener("pointermove", (event) => {
      if (!dragging) return;
      const dx = event.clientX - lastX;
      const dy = event.clientY - lastY;
      lastX = event.clientX;
      lastY = event.clientY;
      moved += Math.abs(dx) + Math.abs(dy);
      pendingX += dx;
      pendingY += dy;
      scheduleFlush();
    });

    const endDrag = async (event) => {
      if (!dragging) return;
      dragging = false;
      try {
        trackpad.releasePointerCapture(event.pointerId);
      } catch {
        // 指针可能已释放
      }
      // 轻点（几乎未移动）视为左键单击
      if (moved < 6 && Date.now() - startedAt < 400) {
        await post("/api/pointer/click", { button: "left" });
      }
    };
    trackpad.addEventListener("pointerup", endDrag);
    trackpad.addEventListener("pointercancel", endDrag);

    section.querySelectorAll("[data-pointer]").forEach((button) => {
      button.addEventListener("click", () =>
        post("/api/pointer/click", { button: button.dataset.pointer }),
      );
    });
    section.querySelectorAll("[data-scroll]").forEach((button) => {
      const dy = button.dataset.scroll === "up" ? 120 : -120;
      button.addEventListener("click", () => post("/api/pointer/scroll", { dy }));
    });

    const form = $("#remote-input-form");
    const input = $("#remote-input");
    if (form && input) {
      form.addEventListener("submit", async (event) => {
        event.preventDefault();
        const text = input.value;
        if (!text) return;
        try {
          await api("/api/keyboard/text", {
            method: "POST",
            body: JSON.stringify({ text }),
          });
          input.value = "";
        } catch (error) {
          toast(error.message, true);
        }
      });
    }
  }

  async function runAction(action, state, el) {
    try {
      switch (action.type) {
        case "volume_change":
          state.status = await api("/api/volume/master", {
            method: "POST",
            body: JSON.stringify({ delta: action.delta }),
          });
          break;
        case "volume_set":
          state.status = await api("/api/volume/master", {
            method: "POST",
            body: JSON.stringify({ level: action.level }),
          });
          break;
        case "volume_mute_toggle":
          state.status = await api("/api/volume/mute", { method: "POST" });
          break;
        case "media":
          await api(`/api/media/${action.command}`, { method: "POST" });
          state.status = await api("/api/status");
          break;
        case "plugin":
          await api(`/api/plugins/${encodeURIComponent(action.plugin_id)}/run`, {
            method: "POST",
            body: JSON.stringify({ entry: action.entry }),
          });
          state.status = await api("/api/status");
          break;
        case "launch_app":
          await api("/api/apps/launch", {
            method: "POST",
            body: JSON.stringify({ app: action.app }),
          });
          break;
        case "send_key":
          await api("/api/keyboard/key", {
            method: "POST",
            body: JSON.stringify({ key: action.key }),
          });
          break;
        case "pointer_click":
          await api("/api/pointer/click", {
            method: "POST",
            body: JSON.stringify({ button: action.button }),
          });
          break;
        default:
          toast(`未知操作：${action.type}`, true);
          return;
      }
      renderStatus(state);
      flashButton(el);
      if (action.type === "plugin") {
        // 立即刷新 OBS 状态，让按钮显示最新状态而非仅提示“已按下”
        await refreshObsState(state);
      }
    } catch (error) {
      toast(error.message, true);
    }
  }

  function bindSlider(state) {
    const slider = $("#volume-slider");
    let timer = null;

    // 音量卡片内的 − / + / 静音，替代面板上三个独立按钮
    const stepVolume = async (delta, el) => {
      try {
        state.status = await api("/api/volume/master", {
          method: "POST",
          body: JSON.stringify({ delta }),
        });
        renderStatus(state);
        flashButton(el);
      } catch (error) {
        toast(error.message, true);
      }
    };
    $("#volume-down")?.addEventListener("click", (event) =>
      stepVolume(-5, event.currentTarget),
    );
    $("#volume-up")?.addEventListener("click", (event) =>
      stepVolume(5, event.currentTarget),
    );
    $("#volume-mute")?.addEventListener("click", async (event) => {
      try {
        state.status = await api("/api/volume/mute", { method: "POST" });
        renderStatus(state);
        flashButton(event.currentTarget);
      } catch (error) {
        toast(error.message, true);
      }
    });

    slider.addEventListener("input", () => {
      state.dragging = true;
      const level = Number(slider.value);
      $("#volume-value").textContent = `${level}%`;
      clearTimeout(timer);
      timer = setTimeout(async () => {
        try {
          state.status = await api("/api/volume/master", {
            method: "POST",
            body: JSON.stringify({ level }),
          });
          state.dragging = false;
          renderStatus(state);
        } catch (error) {
          state.dragging = false;
          toast(error.message, true);
        }
      }, 100);
    });
  }

  function connectWs(state) {
    let attempt = 0;
    const connect = () => {
      const scheme = location.protocol === "https:" ? "wss" : "ws";
      const token = getToken();
      const query = token ? `?token=${encodeURIComponent(token)}` : "";
      const socket = new WebSocket(`${scheme}://${location.host}/ws${query}`);

      socket.addEventListener("open", () => {
        attempt = 0;
        $("#conn-dot").classList.add("online");
      });

      socket.addEventListener("message", async (event) => {
        let message;
        try {
          message = JSON.parse(event.data);
        } catch {
          return;
        }
        if (message.type === "status") {
          state.status = message.data;
          renderStatus(state);
        } else if (message.type === "config_updated") {
          try {
            state.config = await api("/api/config");
            document.title = `${state.config.ui.title} · RustDeck`;
            renderButtons(state);
            applyInputVisibility(state);
            await refreshObsState(state);
            if (Date.now() > (state.suppressConfigToastUntil || 0)) {
              toast("配置已更新");
            }
          } catch (error) {
            toast(error.message, true);
          }
        } else if (message.type === "plugin_error") {
          toast(`插件错误：${message.data.message}`, true);
        }
      });

      socket.addEventListener("close", () => {
        $("#conn-dot").classList.remove("online");
        attempt += 1;
        setTimeout(connect, Math.min(1000 * 2 ** attempt, 15000));
      });

      socket.addEventListener("error", () => socket.close());
    };
    connect();
  }

  // ---------- 设置 ----------

  async function initSettings() {
    bindTokenDialog();

    const capabilities = await api("/api/capabilities");
    if (capabilities.auth_required && !getToken()) await askToken();

    const config = await api("/api/config");

    // 已安装应用列表，用于「启动应用」的选择提示
    let installedApps = [];
    try {
      installedApps = (await api("/api/apps")).apps || [];
    } catch {
      installedApps = [];
    }
    const findInstalledApp = (value) => {
      const target = String(value || "").trim().toLowerCase();
      if (!target) return null;
      return (
        installedApps.find((app) =>
          [app.display_name, app.name, app.bundle_id, app.path].some(
            (candidate) => candidate && candidate.toLowerCase() === target,
          ),
        ) || null
      );
    };

    const describeApp = (value) => {
      const app = findInstalledApp(value);
      if (app) {
        return app.display_name && app.display_name !== app.name
          ? `将启动：${app.display_name}（${app.path}）`
          : `将启动：${app.path}`;
      }
      return installedApps.length
        ? "未匹配到已安装应用，将按名称或路径尝试启动"
        : "未检测到已安装应用，请填写应用的完整路径";
    };

    const appOptions = $("#app-options");
    if (appOptions) {
      appOptions.innerHTML = "";
      for (const app of installedApps) {
        const option = document.createElement("option");
        // 优先显示应用显示名（Windows 为开始菜单快捷方式名，Linux 为桌面入口名），路径作为补充说明
        option.value = app.display_name || app.name;
        option.label =
          app.display_name && app.display_name !== app.name
            ? `${app.name} · ${app.path}`
            : app.path;
        appOptions.append(option);
      }
    }

    try {
      const network = await api("/api/network");
      $("#lan-url").textContent = network.url;
    } catch (error) {
      $("#lan-url").textContent = `${location.protocol}//${location.host}`;
    }
    $("#port").value = config.server.port;
    $("#title").value = config.ui.title;
    $("#trackpad-enabled").checked = !config.input || config.input.trackpad !== false;
    $("#remote-text-enabled").checked =
      !config.input || config.input.remote_text !== false;
    if (config.server.auth_token_set) {
      $("#token").placeholder = "已设置，留空保持不变";
    }

    $("#obs-enabled").checked = config.obs.enabled;
    $("#obs-host").value = config.obs.host;
    $("#obs-port").value = config.obs.port;
    if (config.obs.password_set) {
      $("#obs-password").placeholder = "已设置，留空保持不变";
    }

    const obsScan = $("#obs-scan");
    const obsQrFile = $("#obs-qr-file");
    if (obsScan && obsQrFile) {
      obsScan.addEventListener("click", () => obsQrFile.click());
      obsQrFile.addEventListener("change", async () => {
        const file = obsQrFile.files && obsQrFile.files[0];
        if (!file) return;
        try {
          const info = await api("/api/obs/qr", {
            method: "POST",
            headers: { "Content-Type": file.type || "application/octet-stream" },
            body: file,
          });
          $("#obs-host").value = info.host;
          $("#obs-port").value = info.port;
          if (info.password) $("#obs-password").value = info.password;
          $("#obs-enabled").checked = true;
          toast("已识别 OBS 连接信息，确认后点击保存");
        } catch (error) {
          toast(error.message, true);
        } finally {
          obsQrFile.value = "";
        }
      });
    }

    loadPluginList();

    renderCapabilities(capabilities);

    let buttons = config.buttons.map(cloneButton);
    const editor = $("#button-editor");
    // 展开状态按按钮对象记录，重排或修改类型后仍能保持展开
    const expanded = new Set();

    // ---------- 自动保存 ----------
    const autosaveStatus = $("#autosave-status");
    let autosaveTimer = null;
    let autosaveStatusTimer = null;

    const setAutoSaveStatus = (text, isError = false) => {
      if (!autosaveStatus) return;
      autosaveStatus.textContent = text;
      autosaveStatus.classList.toggle("error", isError);
      clearTimeout(autosaveStatusTimer);
      if (text && !isError) {
        autosaveStatusTimer = setTimeout(() => {
          autosaveStatus.textContent = "";
        }, 2000);
      }
    };

    // 校验并规范化按钮 ID；auto 模式不改写输入框，manual 模式写回数组
    const normalizeButtonIds = (mutate) => {
      const ids = new Set();
      const result = [];
      for (const button of buttons) {
        const id = button.id.trim();
        if (!id || ids.has(id)) return null;
        ids.add(id);
        if (mutate) button.id = id;
        result.push({ ...button, id });
      }
      return result;
    };

    const collectPayload = (secrets, payloadButtons) => ({
      server: {
        bind: config.server.bind,
        port: Number($("#port").value),
        auth_token: secrets
          ? secrets.clearToken
            ? ""
            : secrets.tokenValue || null
          : null,
      },
      ui: { title: $("#title").value.trim() || "RustDeck" },
      input: {
        trackpad: $("#trackpad-enabled").checked,
        remote_text: $("#remote-text-enabled").checked,
      },
      obs: {
        enabled: $("#obs-enabled").checked,
        host: $("#obs-host").value.trim() || "127.0.0.1",
        port: Number($("#obs-port").value) || 4455,
        password: secrets
          ? secrets.clearObsPassword
            ? ""
            : secrets.obsPassword || null
          : null,
      },
      buttons: payloadButtons,
    });

    const validateForAutoSave = () => {
      const port = Number($("#port").value);
      if (!Number.isInteger(port) || port < 1 || port > 65535) {
        setAutoSaveStatus("端口无效，未自动保存", true);
        return null;
      }
      if ($("#obs-enabled").checked) {
        const obsPort = Number($("#obs-port").value);
        if (!Number.isInteger(obsPort) || obsPort < 1 || obsPort > 65535) {
          setAutoSaveStatus("OBS 端口无效，未自动保存", true);
          return null;
        }
        if (!$("#obs-host").value.trim()) {
          setAutoSaveStatus("OBS 地址为空，未自动保存", true);
          return null;
        }
      }
      if (!$("#title").value.trim()) {
        setAutoSaveStatus("标题为空，未自动保存", true);
        return null;
      }
      const payloadButtons = normalizeButtonIds(false);
      if (!payloadButtons) {
        setAutoSaveStatus("按钮 ID 为空或重复，未自动保存", true);
        return null;
      }
      return collectPayload(null, payloadButtons);
    };

    const persistConfig = async (manual) => {
      clearTimeout(autosaveTimer);

      const secrets = manual
        ? {
            tokenValue: $("#token").value.trim(),
            clearToken: $("#clear-token").checked,
            obsPassword: $("#obs-password").value,
            clearObsPassword: $("#clear-obs-password").checked,
          }
        : null;

      let payload;
      if (manual) {
        const port = Number($("#port").value);
        if (!Number.isInteger(port) || port < 1 || port > 65535) {
          toast("端口无效", true);
          return;
        }
        const payloadButtons = normalizeButtonIds(true);
        if (!payloadButtons) {
          toast("按钮 ID 不能为空且不能重复", true);
          return;
        }
        payload = collectPayload(secrets, payloadButtons);
      } else {
        payload = validateForAutoSave();
        if (!payload) return;
      }

      try {
        await api("/api/config", {
          method: "POST",
          body: JSON.stringify(payload),
        });
        if (manual) {
          if (secrets.clearToken) {
            localStorage.removeItem(TOKEN_KEY);
            $("#clear-token").checked = false;
          } else if (secrets.tokenValue) {
            localStorage.setItem(TOKEN_KEY, secrets.tokenValue);
          }
          $("#token").value = "";
          $("#obs-password").value = "";
          $("#clear-obs-password").checked = false;
          setAutoSaveStatus("已保存");
          toast("已保存");
        } else {
          setAutoSaveStatus("已自动保存");
        }
      } catch (error) {
        if (manual) toast(error.message, true);
        else setAutoSaveStatus(`自动保存失败：${error.message}`, true);
      }
    };

    const scheduleAutoSave = () => {
      clearTimeout(autosaveTimer);
      setAutoSaveStatus("待保存…");
      autosaveTimer = setTimeout(() => persistConfig(false), 500);
    };

    const categoryOrder = [
      "音量",
      "媒体",
      "OBS",
      "应用",
      "按键",
      "鼠标",
      "插件",
      "其他",
    ];

    const categoryOf = (button) => {
      const action = button.action || {};
      switch (action.type) {
        case "volume_set":
        case "volume_change":
        case "volume_mute_toggle":
          return "音量";
        case "media":
          return "媒体";
        case "plugin":
          return action.plugin_id === "obs" ? "OBS" : "插件";
        case "launch_app":
          return "应用";
        case "send_key":
          return "按键";
        case "pointer_click":
          return "鼠标";
        default:
          return "其他";
      }
    };

    const categoryRank = (category) => {
      const index = categoryOrder.indexOf(category);
      return index === -1 ? categoryOrder.length : index;
    };

    const actionTypeLabel = (type) => {
      const labels = {
        volume_change: "音量增减",
        volume_set: "设置音量",
        volume_mute_toggle: "静音切换",
        media: "媒体控制",
        plugin: "插件",
        launch_app: "启动应用",
        send_key: "发送按键",
        pointer_click: "鼠标点击",
      };
      return labels[type] || type;
    };

    const moveWithinGroup = (button, direction) => {
      const category = categoryOf(button);
      const siblings = buttons.filter((item) => categoryOf(item) === category);
      const position = siblings.indexOf(button);
      const target = siblings[position + direction];
      if (!target) return;
      const from = buttons.indexOf(button);
      const to = buttons.indexOf(target);
      [buttons[from], buttons[to]] = [buttons[to], buttons[from]];
      renderEditor();
      scheduleAutoSave();
    };

    const renderEditor = () => {
      editor.innerHTML = "";
      if (buttons.length === 0) {
        const empty = document.createElement("p");
        empty.className = "empty";
        empty.textContent = "还没有按钮，点击「新增」添加。";
        editor.append(empty);
        return;
      }

      // 按动作类型自动分类，避免设置页出现一长串同等权重的条目
      const groups = new Map();
      for (const button of buttons) {
        const category = categoryOf(button);
        if (!groups.has(category)) groups.set(category, []);
        groups.get(category).push(button);
      }
      const sorted = [...groups.entries()].sort((a, b) => {
        const rank = categoryRank(a[0]) - categoryRank(b[0]);
        return rank !== 0 ? rank : a[0].localeCompare(b[0], "zh");
      });

      for (const [category, items] of sorted) {
        const group = document.createElement("div");
        group.className = "button-group";

        const head = document.createElement("div");
        head.className = "button-group-head";
        const title = document.createElement("span");
        title.textContent = category;
        const count = document.createElement("span");
        count.className = "button-group-count";
        count.textContent = String(items.length);
        head.append(title, count);

        const body = document.createElement("div");
        body.className = "button-group-body";
        items.forEach((button, index) => body.append(buildRow(button, index)));

        group.append(head, body);
        editor.append(group);
      }
    };

    function buildRow(button, index) {
      const row = document.createElement("div");
      row.className = "button-row";
      if (button.visible === false) row.classList.add("is-hidden");
      const isExpanded = expanded.has(button);
      row.classList.toggle("is-expanded", isExpanded);

      const head = document.createElement("div");
      head.className = "row-head";

      // 折叠时只显示这一行摘要，点击展开详细设置
      const toggle = document.createElement("button");
      toggle.type = "button";
      toggle.className = "row-toggle";
      toggle.setAttribute("aria-expanded", String(isExpanded));

      const chevron = document.createElement("span");
      chevron.className = "row-chevron";
      chevron.textContent = "▸";

      const order = document.createElement("span");
      order.className = "row-index";
      order.textContent = String(index + 1);

      const summaryIcon = document.createElement("span");
      summaryIcon.className = "row-summary-icon";
      summaryIcon.textContent = button.icon || "•";

      const summaryLabel = document.createElement("span");
      summaryLabel.className = "row-summary-label";
      summaryLabel.textContent = button.label || button.id;

      const summaryId = document.createElement("span");
      summaryId.className = "row-summary-id";
      summaryId.textContent = button.id;

      const summaryType = document.createElement("span");
      summaryType.className = "row-summary-type";
      summaryType.textContent = actionTypeLabel(button.action.type);

      const hiddenBadge = document.createElement("span");
      hiddenBadge.className = "row-summary-hidden";
      hiddenBadge.textContent = "已隐藏";
      // 用内联样式确保可见按钮完全不出现该标记
      hiddenBadge.style.display = button.visible === false ? "" : "none";

      toggle.append(
        chevron,
        order,
        summaryIcon,
        summaryLabel,
        summaryId,
        summaryType,
        hiddenBadge,
      );
      toggle.addEventListener("click", () => {
        const open = !row.classList.contains("is-expanded");
        row.classList.toggle("is-expanded", open);
        toggle.setAttribute("aria-expanded", String(open));
        if (open) expanded.add(button);
        else expanded.delete(button);
      });

      const actions = document.createElement("div");
      actions.className = "row-actions";

      const visibility = document.createElement("label");
      visibility.className = "row-visibility";
      visibility.title = "在控制面板显示或隐藏";
      const visibleInput = document.createElement("input");
      visibleInput.type = "checkbox";
      visibleInput.checked = button.visible !== false;
      const visibilityText = document.createElement("span");
      visibilityText.textContent = "显示";
      visibleInput.addEventListener("change", () => {
        button.visible = visibleInput.checked;
        row.classList.toggle("is-hidden", !visibleInput.checked);
        hiddenBadge.style.display = visibleInput.checked ? "none" : "";
      });
      visibility.append(visibleInput, visibilityText);

      actions.append(visibility);
      head.append(toggle, actions);
      row.append(head);

      const fields = document.createElement("div");
      fields.className = "row-fields";

      const updateSummary = () => {
        summaryIcon.textContent = button.icon || "•";
        summaryLabel.textContent = button.label || button.id;
        summaryId.textContent = button.id;
        summaryType.textContent = actionTypeLabel(button.action.type);
      };

      fields.append(
        field(
          "ID",
          input(
            button.id,
            (value) => {
              button.id = value;
              updateSummary();
            },
            "text",
            "button id",
          ),
        ),
        field(
          "名称",
          input(
            button.label,
            (value) => {
              button.label = value;
              updateSummary();
            },
            "text",
            "按钮文字",
          ),
        ),
        field(
          "图标",
          input(
            button.icon,
            (value) => {
              button.icon = value;
              updateSummary();
            },
            "text",
            "emoji",
          ),
        ),
        field("颜色", colorField(button, scheduleAutoSave)),
        field(
          "大小",
          sizeSelect(button.size || "medium", (value) => {
            button.size = value;
          }),
        ),
        field(
          "类型",
          typeSelect(button.action.type, (type) => {
            button.action = defaultAction(type);
            renderEditor();
          }),
        ),
      );

      const params = document.createElement("div");
      params.className = "row-params";
      params.append(...actionFields(button.action));
      fields.append(params);
      row.append(fields);

      // 排序与删除只在展开后出现，保持折叠行清爽
      const footer = document.createElement("div");
      footer.className = "row-footer";
      footer.append(
        iconButton("↑ 上移", "上移", () => moveWithinGroup(button, -1)),
        iconButton("↓ 下移", "下移", () => moveWithinGroup(button, 1)),
        iconButton(
          "删除",
          "删除",
          () => {
            expanded.delete(button);
            buttons.splice(buttons.indexOf(button), 1);
            renderEditor();
            scheduleAutoSave();
          },
          "danger",
        ),
      );
      row.append(footer);
      return row;
    }

    function actionFields(action) {
      switch (action.type) {
        case "volume_change":
          return [
            field(
              "步进",
              numberInput(action.delta, (value) => (action.delta = value), -100, 100),
            ),
          ];
        case "volume_set":
          return [
            field(
              "音量",
              numberInput(action.level, (value) => (action.level = value), 0, 100),
            ),
          ];
        case "media":
          return [
            field("命令", commandSelect(action.command, (value) => (action.command = value))),
          ];
        case "plugin":
          return [
            field(
              "插件 ID",
              input(action.plugin_id, (value) => (action.plugin_id = value), "text", "example"),
            ),
            field(
              "入口",
              input(action.entry, (value) => (action.entry = value), "text", "on_press"),
            ),
          ];
        case "launch_app": {
          const appHint = hint(describeApp(action.app));
          const appInput = input(
            action.app,
            (value) => {
              action.app = value;
              appHint.textContent = describeApp(value);
            },
            "text",
            "选择应用或填写完整路径",
          );
          appInput.setAttribute("list", "app-options");
          return [
            field("应用", appInput),
            appHint,
            hint(
              installedApps.length
                ? `已检测到 ${installedApps.length} 个应用，支持显示名、文件名或完整路径`
                : "未检测到已安装应用，请填写应用的完整路径",
            ),
          ];
        }
        case "send_key":
          return [
            field(
              "按键 / 组合键",
              input(action.key, (value) => (action.key = value), "text", "cmd+shift+f"),
            ),
            hint(
              "单键：space、left、f1、a–z；组合键：ctrl+shift+f、ctrl+alt+left。macOS 可用 cmd/⌘，Windows/Linux 的 cmd 会映射为 Win/Super 键",
            ),
          ];
        case "pointer_click":
          return [
            field("按钮", clickSelect(action.button, (value) => (action.button = value))),
          ];
        default:
          return [hint("此操作无需参数")];
      }
    }

    $("#add-button").addEventListener("click", () => {
      const button = {
        id: `button_${buttons.length + 1}`,
        label: "新按钮",
        icon: "•",
        color: "",
        size: "medium",
        visible: true,
        action: { type: "media", command: "play_pause" },
      };
      buttons.push(button);
      expanded.add(button);
      renderEditor();
      scheduleAutoSave();
    });

    $("#settings-form").addEventListener("submit", (event) => {
      event.preventDefault();
      persistConfig(true);
    });

    // 除敏感字段外，修改后自动保存；「保存」按钮仍保留，用于提交 Token / OBS 密码等
    const skipAutoSave = (target) =>
      [
        "token",
        "clear-token",
        "obs-password",
        "clear-obs-password",
        "obs-qr-file",
      ].includes(target.id);
    const settingsForm = $("#settings-form");
    for (const eventName of ["input", "change"]) {
      settingsForm.addEventListener(eventName, (event) => {
        if (skipAutoSave(event.target)) return;
        scheduleAutoSave();
      });
    }

    renderEditor();
  }

  function renderCapabilities(capabilities) {
    const list = $("#capabilities");
    const rows = [
      ["平台", capabilities.platform],
      ["主音量", capabilities.master_volume],
      ["应用音量", capabilities.app_volume],
      ["正在播放", capabilities.now_playing],
      ["媒体控制", capabilities.media],
      ["OBS 控制", capabilities.obs],
      ["鼠标控制", capabilities.pointer],
      ["键盘输入", capabilities.keyboard],
      ["启动应用", capabilities.app_launch],
    ];
    list.innerHTML = "";
    for (const [label, value] of rows) {
      const item = document.createElement("li");
      const key = document.createElement("span");
      key.textContent = label;
      const val = document.createElement("span");
      if (typeof value === "boolean") {
        val.textContent = value ? "✓ 支持" : "✗ 不支持";
        if (!value) val.className = "unsupported";
      } else {
        val.textContent = String(value);
      }
      item.append(key, val);
      list.append(item);
    }
  }

  async function loadPluginList() {
    const list = $("#plugin-list");
    if (!list) return;
    let plugins;
    try {
      plugins = await api("/api/plugins");
    } catch (error) {
      list.innerHTML = "";
      const item = document.createElement("li");
      item.textContent = `插件加载失败：${error.message}`;
      list.append(item);
      return;
    }
    list.innerHTML = "";
    if (plugins.length === 0) {
      const item = document.createElement("li");
      item.textContent = "未发现插件（把 .rhai 放到 plugins/ 目录后重启）";
      list.append(item);
      return;
    }
    for (const plugin of plugins) {
      const item = document.createElement("li");
      item.className = "plugin-item";

      const head = document.createElement("div");
      head.className = "plugin-head";

      const name = document.createElement("span");
      name.className = "plugin-name";
      name.textContent = plugin.name || plugin.id;

      const id = document.createElement("span");
      id.className = "plugin-badge";
      id.textContent = plugin.id;

      head.append(name, id);
      if (plugin.version) {
        const version = document.createElement("span");
        version.className = "plugin-badge";
        version.textContent = `v${plugin.version}`;
        head.append(version);
      }
      item.append(head);

      if (plugin.description) {
        const desc = document.createElement("p");
        desc.className = "plugin-desc";
        desc.textContent = plugin.description;
        item.append(desc);
      }

      const entries = document.createElement("div");
      entries.className = "plugin-entries";
      const functions = plugin.functions || [];
      if (functions.length === 0) {
        const empty = document.createElement("span");
        empty.className = "plugin-entry";
        empty.textContent = "无入口";
        entries.append(empty);
      } else {
        for (const fn of functions) {
          const chip = document.createElement("span");
          chip.className = "plugin-entry";
          chip.textContent = fn;
          entries.append(chip);
        }
      }
      item.append(entries);
      list.append(item);
    }
  }

  // ---------- 工具函数 ----------

  function cloneButton(button) {
    return JSON.parse(JSON.stringify(button));
  }

  function defaultAction(type) {
    switch (type) {
      case "volume_set":
        return { type, level: 50 };
      case "volume_change":
        return { type, delta: 5 };
      case "volume_mute_toggle":
        return { type };
      case "plugin":
        return { type, plugin_id: "", entry: "on_press" };
      case "launch_app":
        return { type, app: "" };
      case "send_key":
        return { type, key: "space" };
      case "pointer_click":
        return { type, button: "left" };
      default:
        return { type: "media", command: "play_pause" };
    }
  }

  function field(labelText, control) {
    const wrapper = document.createElement("label");
    wrapper.className = "field";
    const label = document.createElement("span");
    label.textContent = labelText;
    wrapper.append(label, control);
    return wrapper;
  }

  function colorField(button, onChange = () => {}) {
    const wrap = document.createElement("div");
    wrap.className = "color-field";

    const picker = document.createElement("input");
    picker.type = "color";
    picker.className = "color-picker";

    const value = document.createElement("span");
    value.className = "color-value";

    const reset = document.createElement("button");
    reset.type = "button";
    reset.className = "mini-button";
    reset.textContent = "默认";

    const sync = () => {
      const isDefault = !button.color;
      picker.value = button.color || "#4f9cf9";
      value.textContent = isDefault ? "默认配色" : button.color;
      wrap.classList.toggle("is-default", isDefault);
    };

    picker.addEventListener("input", () => {
      button.color = picker.value;
      sync();
    });
    reset.addEventListener("click", () => {
      button.color = "";
      sync();
      onChange();
    });

    sync();
    wrap.append(picker, value, reset);
    return wrap;
  }

  function input(value, onChange, type = "text", placeholder = "") {
    const el = document.createElement("input");
    el.type = type;
    el.value = value ?? "";
    el.placeholder = placeholder;
    el.addEventListener("input", () => onChange(el.value));
    return el;
  }

  function numberInput(value, onChange, min, max) {
    const el = document.createElement("input");
    el.type = "number";
    el.value = value ?? 0;
    el.min = String(min);
    el.max = String(max);
    el.addEventListener("input", () => onChange(Number(el.value)));
    return el;
  }

  function typeSelect(current, onChange) {
    const select = document.createElement("select");
    const types = [
      ["volume_change", "音量增减"],
      ["volume_set", "设置音量"],
      ["volume_mute_toggle", "静音切换"],
      ["media", "媒体控制"],
      ["plugin", "插件"],
      ["launch_app", "启动应用"],
      ["send_key", "发送按键"],
      ["pointer_click", "鼠标点击"],
    ];
    for (const [value, label] of types) {
      const option = document.createElement("option");
      option.value = value;
      option.textContent = label;
      if (value === current) option.selected = true;
      select.append(option);
    }
    select.addEventListener("change", () => onChange(select.value));
    return select;
  }

  function sizeSelect(current, onChange) {
    const select = document.createElement("select");
    const options = [
      ["small", "小"],
      ["medium", "中"],
      ["large", "大"],
    ];
    for (const [value, label] of options) {
      const option = document.createElement("option");
      option.value = value;
      option.textContent = label;
      if (value === current) option.selected = true;
      select.append(option);
    }
    select.addEventListener("change", () => onChange(select.value));
    return select;
  }

  function clickSelect(current, onChange) {
    const select = document.createElement("select");
    const options = [
      ["left", "左键"],
      ["right", "右键"],
      ["double", "双击"],
    ];
    for (const [value, label] of options) {
      const option = document.createElement("option");
      option.value = value;
      option.textContent = label;
      if (value === current) option.selected = true;
      select.append(option);
    }
    select.addEventListener("change", () => onChange(select.value));
    return select;
  }

  function commandSelect(current, onChange) {
    const select = document.createElement("select");
    const commands = [
      ["play_pause", "播放/暂停"],
      ["next", "下一首"],
      ["prev", "上一首"],
      ["stop", "停止"],
    ];
    for (const [value, label] of commands) {
      const option = document.createElement("option");
      option.value = value;
      option.textContent = label;
      if (value === current) option.selected = true;
      select.append(option);
    }
    select.addEventListener("change", () => onChange(select.value));
    return select;
  }

  function iconButton(text, title, onClick, className = "") {
    const button = document.createElement("button");
    button.type = "button";
    button.textContent = text;
    button.title = title;
    button.className = `mini-button ${className}`.trim();
    button.addEventListener("click", onClick);
    return button;
  }

  function hint(text) {
    const el = document.createElement("span");
    el.className = "hint";
    el.textContent = text;
    return el;
  }

  document.addEventListener("DOMContentLoaded", () => {
    const page = document.body.dataset.page;
    const start = page === "settings" ? initSettings : initPanel;
    start().catch((error) => toast(error.message, true));
  });
})();
