"use strict";
// SPDX-License-Identifier: Apache-2.0
// 由 shared/ + 载体源确定性拼接生成（改源后运行 panel-frontend-build.py --write）
// 只编入 carrier=board 目录条目（22 条）
const RR3_BOARD_CATALOG = [{"id":"board.sys.index","group":"board","label":"板侧首页","carrier":"board","method":"GET","path":"/","kind":"static","applies":"","covers":["panel"],"schema":"board.index.v1","widget":"console","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧首页","page":"overview","desc":"板侧首页（board/static）","impact":"只读","order":1},{"id":"board.sys.state","group":"board","label":"板侧运行态","carrier":"board","method":"GET","path":"/api/board/state","kind":"read","applies":"","covers":["health"],"schema":"board.state.v1","widget":"status","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧运行态","page":"overview","desc":"板侧运行态（board/read）","impact":"只读","order":2},{"id":"board.sys.health","group":"board","label":"板侧健康","carrier":"board","method":"GET","path":"/api/board/health","kind":"read","applies":"","covers":["health"],"schema":"board.health.v1","widget":"status","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧健康","page":"overview","desc":"板侧健康（board/read）","impact":"只读","order":3},{"id":"board.sys.bindings","group":"board","label":"板侧绑定","carrier":"board","method":"GET","path":"/api/board/bindings","kind":"read","applies":"","covers":["wiring"],"schema":"board.bindings.v1","widget":"table","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧绑定","page":"overview","desc":"板侧绑定（board/read）","impact":"只读","order":4},{"id":"board.cfg.wifi","group":"board","label":"板侧 WiFi 写入","carrier":"board","method":"POST","path":"/api/board/wifi","kind":"write","applies":"live","covers":["wifi"],"schema":"board.wifi.v1","widget":"form","danger":"medium","confirm":"required","verify":"/api/board/state","audit":"board.wifi","cas":"none","audience":"both","title":"板侧 WiFi 写入","page":"overview","desc":"板侧 WiFi 写入（board/write）","impact":"写配置","order":5},{"id":"board.act.reboot","group":"board","label":"板侧重启","carrier":"board","method":"POST","path":"/api/board/reboot","kind":"action","applies":"","covers":["reboot"],"schema":"board.reboot.v1","widget":"action","danger":"high","confirm":"required","verify":"/api/board/state","audit":"board.reboot","cas":"none","audience":"both","title":"板侧重启","page":"overview","desc":"板侧重启（board/action）","impact":"动作","order":6},{"id":"board.act.oled","group":"board","label":"板侧 OLED 提示","carrier":"board","method":"POST","path":"/api/board/oled","kind":"action","applies":"","covers":["oled"],"schema":"board.oled.v1","widget":"action","danger":"low","confirm":"required","verify":"/api/board/state","audit":"board.oled","cas":"none","audience":"both","title":"板侧 OLED 提示","page":"overview","desc":"板侧 OLED 提示（board/action）","impact":"动作","order":7},{"id":"board.act.play","group":"board","label":"板侧本地播放","carrier":"board","method":"POST","path":"/api/board/play","kind":"action","applies":"","covers":["speaker"],"schema":"board.play.v1","widget":"action","danger":"low","confirm":"required","verify":"/api/board/state","audit":"board.play","cas":"none","audience":"both","title":"板侧本地播放","page":"overview","desc":"板侧本地播放（board/action）","impact":"动作","order":8},{"id":"board.cfg.cloud","group":"board","label":"板侧云 TTS 配置","carrier":"board","method":"POST","path":"/api/board/cloud","kind":"write","applies":"","covers":["cloud"],"schema":"board.cloud.v1","widget":"form","danger":"medium","confirm":"required","verify":"/api/board/state","audit":"board.cloud","cas":"none","audience":"both","title":"板侧云 TTS 配置","page":"overview","desc":"板侧云 TTS 配置（board/write）","impact":"写配置","order":9},{"id":"board.act.say","group":"board","label":"板侧云朗读","carrier":"board","method":"POST","path":"/api/board/say","kind":"action","applies":"","covers":["speaker","cloud"],"schema":"board.say.v1","widget":"action","danger":"low","confirm":"required","verify":"/api/board/state","audit":"board.say","cas":"none","audience":"both","title":"板侧云朗读","page":"overview","desc":"板侧云朗读（board/action）","impact":"动作","order":10},{"id":"board.act.stop","group":"board","label":"板侧停止播报","carrier":"board","method":"POST","path":"/api/board/stop","kind":"action","applies":"","covers":["speaker","dialog"],"schema":"board.stop.v1","widget":"action","danger":"low","confirm":"required","verify":"/api/board/state","audit":"board.stop","cas":"none","audience":"both","title":"板侧停止播报","page":"overview","desc":"板侧停止播报（board/action）","impact":"动作","order":11},{"id":"board.act.dialog","group":"board","label":"板侧对话轮触发","carrier":"board","method":"POST","path":"/api/board/dialog","kind":"action","applies":"","covers":["dialog"],"schema":"board.dialog.v1","widget":"action","danger":"low","confirm":"required","verify":"/api/board/state","audit":"board.dialog","cas":"none","audience":"both","title":"板侧对话轮触发","page":"overview","desc":"板侧对话轮触发（board/action）","impact":"动作","order":12},{"id":"board.sys.js","group":"board","label":"板侧脚本","carrier":"board","method":"GET","path":"/app.js","kind":"static","applies":"","covers":["panel"],"schema":"board.asset.v1","widget":"console","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧脚本","page":"overview","desc":"板侧面板脚本（共享源 board 载体构建产物）","impact":"只读","order":13},{"id":"board.sys.css","group":"board","label":"板侧样式","carrier":"board","method":"GET","path":"/app.css","kind":"static","applies":"","covers":["panel"],"schema":"board.asset.v1","widget":"console","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧样式","page":"overview","desc":"板侧面板样式（共享源 board 载体构建产物）","impact":"只读","order":14},{"id":"board.auth.status","group":"board","label":"板侧会话状态","carrier":"board","method":"GET","path":"/api/board/auth/status","kind":"auth","applies":"","covers":["auth"],"schema":"board.auth.v1","widget":"status","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧会话状态","page":"overview","desc":"板侧会话态与能力读面（authenticated/csrf/cloud）","impact":"只读","order":15},{"id":"board.auth.login","group":"board","label":"板侧令牌登录","carrier":"board","method":"POST","path":"/api/board/auth/login","kind":"auth","applies":"","covers":["auth"],"schema":"board.auth.v1","widget":"form","danger":"low","confirm":"none","verify":"","audit":"board.auth.login","cas":"none","audience":"both","title":"板侧令牌登录","page":"overview","desc":"令牌登录换 HttpOnly 会话与内存 CSRF（限速锁定不绕过）","impact":"登录","order":16},{"id":"board.auth.logout","group":"board","label":"板侧会话注销","carrier":"board","method":"POST","path":"/api/board/auth/logout","kind":"auth","applies":"","covers":["auth"],"schema":"board.auth.v1","widget":"action","danger":"low","confirm":"none","verify":"","audit":"board.auth.logout","cas":"none","audience":"both","title":"板侧会话注销","page":"overview","desc":"清会话 Cookie 并注销服务端会话","impact":"登录","order":17},{"id":"board.sys.audit","group":"board","label":"板侧审计环","carrier":"board","method":"GET","path":"/api/board/audit","kind":"read","applies":"","covers":["audit"],"schema":"board.audit.v1","widget":"log","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧审计环","page":"overview","desc":"板侧有界审计环只读回放（最近 12 条）","impact":"只读","order":18},{"id":"board.act.servo","group":"board","label":"板侧云台舵机控制","carrier":"board","method":"POST","path":"/api/board/servo","kind":"action","applies":"","covers":["servo"],"schema":"board.servo.v1","widget":"action","danger":"low","confirm":"required","verify":"/api/board/state","audit":"board.servo","cas":"none","audience":"both","title":"板侧云台舵机控制","page":"overview","desc":"面板控制水平/俯仰舵机（行程闭门 + 作业队列，结果以 state 回读为准）","impact":"动作","order":19},{"id":"board.act.face","group":"board","label":"板侧表情触发","carrier":"board","method":"POST","path":"/api/board/face","kind":"action","applies":"","covers":["face"],"schema":"board.face.v1","widget":"action","danger":"low","confirm":"required","verify":"/api/board/state","audit":"board.face","cas":"none","audience":"both","title":"板侧表情触发","page":"overview","desc":"16 表情白名单触发，可选 hold_ms 到点回落 idle","impact":"动作","order":20},{"id":"board.cfg.cloud_get","group":"board","label":"板侧云配置读回","carrier":"board","method":"GET","path":"/api/board/cloud","kind":"read","applies":"","covers":["cloud"],"schema":"board.cloud.read.v1","widget":"form","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧云配置读回","page":"overview","desc":"读回非密钥字段与 key_set 布尔（key 零回显）供面板预填","impact":"只读","order":21},{"id":"board.cfg.wifi_get","group":"board","label":"板侧 WiFi 记录读回","carrier":"board","method":"GET","path":"/api/board/wifi","kind":"read","applies":"","covers":["wifi"],"schema":"board.wifi.read.v1","widget":"table","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧 WiFi 记录读回","page":"overview","desc":"读回当前 SSID 与历史 WiFi 名称记录（不保存/不回显密码）","impact":"只读","order":22}];


// SPDX-License-Identifier: Apache-2.0
// 面板共享 UI 原语（host / board 双载体同源）：DOM 取点、消息/重试、请求超时、
// 错误码文案、危险级 fail-closed、确认弹窗与写失败策略；改此文件同时影响两载体。
const $ = (id) => document.getElementById(id);
function rr3DegText(caps) {
  const d = caps && caps.degraded;
  if (!d || !Object.keys(d).length) return "";
  if (d.voice_local === false) {
    return "降级：voice_local=false，reason=" + (d.reason || "unknown");
  }
  return "降级：" + Object.entries(d).map(([k, v]) => k + "=" + v).join("，");
}
function rr3DegList(list) {
  if (!Array.isArray(list) || !list.length) return "";
  return "降级：" + list.map((d) => (d.module || "?") + "(" + (d.detail || d.kind || "") + ")").join("、");
}
function setMsg(id, text, ok) {
  const el = $(id);
  el.textContent = text;
  if (el.setAttribute) el.setAttribute("aria-live", "polite");
  el.className = "msg " + (ok === undefined ? "" : ok ? "ok" : "bad");
}
function setRetry(id, text, fn, label) {
  const el = $(id);
  el.textContent = text + " ";
  if (el.setAttribute) el.setAttribute("aria-live", "polite");
  el.className = "msg bad";
  const b = document.createElement("button");
  b.className = "btn";
  b.textContent = label || "重试";
  b.onclick = () => withBusy(b, fn);
  el.appendChild(b);
}
const API_TIMEOUT_MS = 8000;
let busyCount = 0;
function busyPaint() {
  const el = $("busybar");
  if (!el) return;
  el.hidden = busyCount === 0;
  el.textContent = busyCount ? "请求处理中（" + busyCount + "）…" : "";
}
async function withBusy(btn, fn) {
  busyCount += 1;
  busyPaint();
  const old = btn ? btn.textContent : "";
  if (btn) { btn.disabled = true; btn.textContent = "处理中…"; }
  try { return await fn(); }
  finally {
    busyCount = Math.max(0, busyCount - 1);
    busyPaint();
    if (btn) { btn.disabled = false; btn.textContent = old; }
  }
}
function apiErrText(status, v) {
  const detail = v && v.error ? String(v.error) : "";
  if (status === 401) return "会话已失效，请重新登录";
  if (status === 403) return "被安全门拒绝" + (detail ? "：" + detail : "");
  if (status === 409) return "CAS 冲突，请刷新后重试" + (detail ? "：" + detail : "");
  if (status === 428) return "须先完成确认（" + (detail || "缺确认令牌或期望旧值") + "）";
  if (status === 429) return "操作过于频繁，请稍后重试";
  if (status >= 500) return "服务端异常（HTTP " + status + "）" + (detail ? "：" + detail : "");
  return detail || ("HTTP " + status);
}
async function rawFetch(path, opt, timeoutMs) {
  const ms = timeoutMs || API_TIMEOUT_MS;
  const ctl = new AbortController();
  const timer = setTimeout(() => ctl.abort(), ms);
  try {
    return await fetch(path, Object.assign({ signal: ctl.signal }, opt));
  } catch (e) {
    if (e && e.name === "AbortError") throw new Error("请求超时（" + Math.round(ms / 1000) + "s）");
    throw new Error("网络不可用：" + (e && e.message ? e.message : e));
  } finally {
    clearTimeout(timer);
  }
}
let confirmResolve = null;
let confirmReject = null;
let confirmWord = "";
let confirmPrev = null;
function askConfirm(text, opts) {
  if (confirmReject) {
    const j = confirmReject;
    confirmResolve = null;
    confirmReject = null;
    j(new Error("superseded"));
  }
  confirmWord = opts && opts.word ? String(opts.word) : "";
  confirmPrev = typeof document !== "undefined" && document.activeElement ? document.activeElement : null;
  return new Promise((resolve, reject) => {
    confirmResolve = resolve;
    confirmReject = reject;
    $("confirm-text").textContent = text;
    const w = $("confirm-word");
    if (w) {
      w.hidden = !confirmWord;
      w.value = "";
      if (confirmWord) w.placeholder = "输入「" + confirmWord + "」以确认";
    }
    if ($("confirm-err")) $("confirm-err").textContent = "";
    $("confirm").style.display = "flex";
    (confirmWord && w ? w : $("confirm-ok")).focus();
  });
}
function confirmDone(ok) {
  if (ok && confirmWord) {
    const w = $("confirm-word");
    const got = w ? w.value.trim() : "";
    if (got !== confirmWord) {
      if ($("confirm-err")) $("confirm-err").textContent = "请输入确认词「" + confirmWord + "」";
      if (w) w.focus();
      return;
    }
  }
  $("confirm").style.display = "none";
  confirmWord = "";
  const r = confirmResolve;
  const j = confirmReject;
  confirmResolve = null;
  confirmReject = null;
  if (confirmPrev && confirmPrev.focus) {
    try { confirmPrev.focus(); } catch (e) {}
  }
  confirmPrev = null;
  if (r) { r(ok); return; }
  if (j) j(new Error("superseded"));
}
// 危险级 fail-closed：仅明确 low/medium 免确认词；缺省/未知/错型一律按 high。
function dangerWord(d) {
  return d === "low" || d === "medium" ? "" : "确认";
}
// 写失败：409 冲突不提供陈旧重试（按钮改为刷新读面），其余才可原动作重试。
function setWriteFail(id, text, e, retry, refresh) {
  if (e && e.status === 409) {
    if (refresh) setRetry(id, text, refresh, "刷新");
    else setMsg(id, text, false);
    return;
  }
  setRetry(id, text, retry);
}
$("confirm-ok").onclick = () => confirmDone(true);
$("confirm-no").onclick = () => confirmDone(false);
document.addEventListener("keydown", (ev) => {
  if (!confirmResolve) return;
  if (ev.key === "Escape") { confirmDone(false); return; }
  if (ev.key !== "Tab") return;
  const box = $("confirm");
  const all = box && box.querySelectorAll ? Array.from(box.querySelectorAll("button, input")) : [];
  const f = all.filter((x) => !x.hidden && !x.disabled);
  if (!f.length) return;
  const first = f[0];
  const last = f[f.length - 1];
  if (ev.shiftKey && document.activeElement === first) { ev.preventDefault(); last.focus(); }
  else if (!ev.shiftKey && document.activeElement === last) { ev.preventDefault(); first.focus(); }
});
// 无障碍基线（R4-f）：未显式命名的表单控件以 placeholder/title 补 aria-label；
// 弹窗补 role=dialog/aria-modal；导航/主区补 aria-label；幂等，DOM 就绪后执行一次。
function rr3A11yInit() {
  if (!document || !document.querySelectorAll) return;
  document.querySelectorAll("input, select, textarea").forEach((el) => {
    if (el.getAttribute("aria-label")) return;
    if (el.id && document.querySelector('label[for="' + el.id + '"]')) return;
    if (el.closest && el.closest("label")) return;
    const ph = el.getAttribute("placeholder") || el.getAttribute("title") || el.id || "输入项";
    el.setAttribute("aria-label", ph);
  });
  document.querySelectorAll("#confirm, #login, .login").forEach((el) => {
    if (!el.getAttribute("role")) el.setAttribute("role", "dialog");
    el.setAttribute("aria-modal", "true");
  });
  const nav = document.querySelector("nav");
  if (nav && !nav.getAttribute("aria-label")) nav.setAttribute("aria-label", "主导航");
  const main = document.querySelector("main");
  if (main && !main.getAttribute("aria-label")) main.setAttribute("aria-label", "面板主体");
}
if (document && document.readyState !== "loading") rr3A11yInit();
else if (document) document.addEventListener("DOMContentLoaded", rr3A11yInit);
// 诊断脱敏：日志/调试展示边界遮蔽密钥样式串（与服务端脱敏同口径）。
function redactLine(line) {
  return String(line)
    .replace(/sk-[A-Za-z0-9_-]{6,}/g, "sk-***")
    .replace(
      /((?:token|password|secret|api[_-]?key|authorization|cookie|bearer)"?\s*[=:]\s*)(?:(?:Bearer|Basic)\s+)?("(?:[^"\\]|\\.)*"|[^\s,}\]&;"']+)/gi,
      "$1***",
    )
    .replace(/\bBearer\s+[A-Za-z0-9._~+/=-]+/gi, "Bearer ***");
}

// SPDX-License-Identifier: Apache-2.0
// 共享 store 与展示组件（host / board 双载体）：读面数据落 store 供跨页复用；
// 组件助手统一文本转义与空值占位（零 innerHTML 注入面）。
const RR3Store = {
  data: { overview: null, health: null, link: null, board: null, catalog: null, state: null, audit: null },
  put(key, value) { this.data[key] = value; return value; },
  get(key) { return this.data[key]; },
};
function rr3TableSet(tb, rows) {
  if (!tb) return;
  tb.textContent = "";
  for (const cells of rows) {
    const tr = document.createElement("tr");
    for (const c of cells) {
      const td = document.createElement("td");
      td.textContent = c === undefined || c === null ? "—" : String(c);
      tr.appendChild(td);
    }
    tb.appendChild(tr);
  }
}
function rr3Badge(text, ok) {
  const s = document.createElement("span");
  s.className = ok ? "ok" : "bad";
  s.textContent = text;
  return s;
}

// SPDX-License-Identifier: Apache-2.0
// board 载体核心：令牌登录换 HttpOnly 会话（CSRF 仅存内存）、状态单请求退避、
// 分页切换、状态渲染（概览/舵机回显/屏幕与表情回显/诊断表）。
let boardCsrf = "";
let boardCloud = false;
let boardAuthed = false;
let boardPoll = null;
let boardInFlight = false;
let boardFails = 0;
let debugUnlocked = false;
let boardState = null;
let servoDirty = false;
let boardServoBounds = { pmin: 60, pmax: 120, pcenter: 90, tmin: -25, tmax: 25, tcenter: 0 };
let boardTheme = "light";
let boardMode = "user";
const BOARD_THEME_MODES = ["light", "dark", "auto"];
const BOARD_POLL_MS = 2000;
const BOARD_POLL_MAX_MS = 30000;
// 移动端锁定：禁双指缩放/双击缩放，页面按设备宽度固定渲染（移动端即移动端）。
document.addEventListener("gesturestart", (e) => e.preventDefault());
document.addEventListener("touchmove", (e) => {
  if (e.touches && e.touches.length > 1) e.preventDefault();
}, { passive: false });
const BOARD_HR = "https" + "://";
const BOARD_PAGES = { overview: "概览", servo: "云台舵机", display: "屏幕与表情", wifi: "网络配网", cloud: "云端模型", audio: "语音播放", diag: "诊断", dev: "开发者" };
const BOARD_DESC = {
  overview: "设备状态与常用入口",
  servo: "水平 90° 居中 · 俯仰 ±25°",
  display: "OLED 预览、全屏文字与表情控制",
  wifi: "WiFi 连接、记录与配网",
  cloud: "OpenAI 兼容 TTS / ASR / LLM 配置",
  audio: "云朗读、本地播放与对话测试",
  diag: "运行态、健康、绑定与审计",
  dev: "维护操作、调试 JSON 与能力目录",
};
function boardTabDesc(name) {
  return BOARD_DESC[name] || "设备管理";
}
const RR3_FACES = [
  ["idle", "待机"], ["blink", "眨眼"], ["talk", "说话"], ["think", "思考"],
  ["happy", "开心"], ["listen", "聆听"], ["turn", "转头"], ["sleepy", "困倦"],
  ["surprised", "惊讶"], ["angry", "生气"], ["sad", "难过"], ["confused", "困惑"],
  ["focus", "专注"], ["love", "喜欢"], ["dizzy", "晕眩"], ["scared", "害怕"],
];
function boardFaceName(id) {
  const hit = RR3_FACES.find((f) => f[0] === id);
  return hit ? hit[1] : id;
}
function boardModeText(v) {
  if (v.frame_mode) return "帧动画";
  if (v.expr_mode) return "表情：" + boardFaceName(v.expression);
  if (v.status_mode) return "姿态状态屏";
  return "文字屏";
}
function boardApplyTheme() {
  let actual = boardTheme;
  if (actual === "auto") {
    actual = window.matchMedia && window.matchMedia("(prefers-color-scheme: dark)").matches ? "dark" : "light";
  }
  document.documentElement.setAttribute("data-theme", actual);
  const b = $("theme-btn");
  if (b) {
    const label = boardTheme === "light" ? "浅色" : boardTheme === "dark" ? "深色" : "自动";
    b.textContent = label;
    b.setAttribute("aria-label", "切换主题（当前：" + label + "）");
  }
}
function boardCycleTheme() {
  const i = BOARD_THEME_MODES.indexOf(boardTheme);
  boardTheme = BOARD_THEME_MODES[(i + 1) % BOARD_THEME_MODES.length];
  boardApplyTheme();
}
function boardSetMode(mode) {
  boardMode = mode === "dev" ? "dev" : "user";
  document.body.classList.toggle("dev-mode", boardMode === "dev");
  $("mode-user").classList.toggle("on", boardMode === "user");
  $("mode-dev").classList.toggle("on", boardMode === "dev");
}
function boardServoCenterTargets() {
  return [boardServoBounds.pcenter, boardServoBounds.tcenter];
}
function boardBackoffNext(fails) {
  const n = Math.max(0, fails - 1);
  return Math.min(BOARD_POLL_MS * Math.pow(2, Math.min(n, 4)), BOARD_POLL_MAX_MS);
}
function boardVal(v) {
  if (v === null || v === undefined) return "—";
  if (Array.isArray(v)) return v.length + " 项";
  if (typeof v === "object") return "对象（" + Object.keys(v).length + " 项）";
  return String(v);
}
function boardShowLogin(msg) {
  $("login").style.display = "flex";
  $("app").hidden = true;
  $("logout").hidden = true;
  $("hdr-sub").textContent = "未登录，请先验证管理令牌";
  $("side-dot").className = "dot";
  $("side-text").textContent = "未连接";
  if ($("chip-cloud")) $("chip-cloud").textContent = "云端 —";
  if (msg) setMsg("login-msg", msg, false);
}
function boardStop() {
  if (boardPoll) { clearTimeout(boardPoll); boardPoll = null; }
  boardInFlight = false;
  boardAuthed = false;
}
async function boardWrite(path, body, opts) {
  const o = opts || {};
  const headers = { "X-RR3-CSRF": boardCsrf };
  let payload = body;
  if (o.raw) headers["Content-Type"] = "application/octet-stream";
  else {
    headers["Content-Type"] = "application/json";
    payload = JSON.stringify(body || {});
  }
  const r = await rawFetch(path, {
    method: "POST", credentials: "same-origin", headers, body: payload,
  }, o.timeoutMs || API_TIMEOUT_MS);
  const v = await r.json().catch(() => ({}));
  if (r.status === 401) {
    boardStop();
    boardCsrf = "";
    boardShowLogin("会话已失效，请重新登录");
  }
  if (!r.ok) {
    const err = new Error(apiErrText(r.status, v));
    err.status = r.status;
    err.body = v;
    throw err;
  }
  if (v && v.ok === false) throw new Error(v.err || "板侧拒绝执行");
  return v;
}
async function boardApi(path) {
  const r = await rawFetch(path, { credentials: "same-origin" });
  const v = await r.json().catch(() => ({}));
  if (r.status === 401) {
    boardStop();
    boardCsrf = "";
    boardShowLogin("会话已失效，请重新登录");
  }
  if (!r.ok) {
    const err = new Error(apiErrText(r.status, v));
    err.status = r.status;
    err.body = v;
    throw err;
  }
  return v;
}
async function boardLogin() {
  const token = $("login-token").value.trim();
  if (!token) { setMsg("login-msg", "请输入板侧管理令牌", false); return; }
  try {
    const r = await rawFetch("/api/board/auth/login", {
      method: "POST", credentials: "same-origin",
      headers: { "Content-Type": "application/json" },
      body: JSON.stringify({ token }),
    });
    const v = await r.json().catch(() => ({}));
    if (!r.ok) throw new Error(apiErrText(r.status, v));
    boardCsrf = v.csrf || "";
    boardCloud = !!v.cloud;
    boardAuthed = true;
    $("login-token").value = "";
    setMsg("login-msg", "", undefined);
    $("login").style.display = "none";
    $("app").hidden = false;
    $("logout").hidden = false;
    boardAfterAuth();
    boardSchedule(BOARD_POLL_MS);
  } catch (e) { setMsg("login-msg", "登录失败：" + e.message, false); }
}
async function boardLogout() {
  try { await boardWrite("/api/board/auth/logout", {}); } catch (e) {}
  boardStop();
  boardCsrf = "";
  boardCloud = false;
  debugUnlocked = false;
  boardState = null;
  boardResetUi();
  boardShowLogin("");
}
function boardSetTab(name) {
  document.querySelectorAll(".tab-btn").forEach((b) => {
    b.classList.toggle("on", b.getAttribute("data-tab") === name);
  });
  document.querySelectorAll("main section").forEach((s) => {
    s.classList.toggle("on", s.id === "tab-" + name);
  });
  if ($("page-title")) $("page-title").textContent = BOARD_PAGES[name] || "概览";
  if ($("hdr-sub") && boardAuthed) $("hdr-sub").textContent = boardTabDesc(name);
}
function boardRenderState(v) {
  boardState = v;
  RR3Store.put("state", v);
  const mode = boardModeText(v);
  $("ov-pan").textContent = v.pan_deg + "°";
  $("ov-tilt").textContent = v.tilt_deg + "°";
  $("ov-mode").textContent = mode;
  $("ov-expr").textContent = boardFaceName(v.expression);
  $("ov-rail").textContent = v.rail_tier + " · " + v.rail_mv + " mV" + (v.rail_valid ? "" : "（无效）");
  $("ov-audio").textContent = (v.audio_on ? "播放中" : "空闲") + (v.audio_seq ? " · 队列 " + v.audio_seq : "");
  const curTab = document.querySelector(".tab-btn.on");
  $("hdr-sub").textContent = boardTabDesc(curTab ? curTab.getAttribute("data-tab") : "overview");
  $("side-dot").className = "dot on";
  $("side-text").textContent = "设备在线";
  if ($("ov-hero-sub")) $("ov-hero-sub").textContent = "在线 · " + mode;
  $("pan-now").textContent = v.pan_deg + "°";
  $("tilt-now").textContent = v.tilt_deg + "°";
  const ppwm = v.pan_pwm_us !== undefined ? v.pan_pwm_us : 0;
  const tpwm = v.tilt_pwm_us !== undefined ? v.tilt_pwm_us : 0;
  $("servo-cur").textContent = "当前：水平 " + v.pan_deg + "° / 俯仰 " + v.tilt_deg + "° · PWM " + ppwm + "/" + tpwm + "µs";
  const pmin = Number(v.pan_min !== undefined ? v.pan_min : 60);
  const pmax = Number(v.pan_max !== undefined ? v.pan_max : 120);
  const tmin = Number(v.tilt_min !== undefined ? v.tilt_min : -25);
  const tmax = Number(v.tilt_max !== undefined ? v.tilt_max : 25);
  const pcenter = Number(v.pan_center !== undefined ? v.pan_center : 90);
  const tcenter = Number(v.tilt_center !== undefined ? v.tilt_center : 0);
  boardServoBounds = { pmin, pmax, pcenter, tmin, tmax, tcenter };
  $("pan-min").textContent = pmin; $("pan-max").textContent = pmax;
  $("tilt-min").textContent = tmin; $("tilt-max").textContent = tmax;
  $("servo-center").textContent = "回中位 " + pcenter + "° / " + tcenter + "°";
  document.querySelectorAll("[data-axis]").forEach((b) => {
    const axis = b.getAttribute("data-axis"), role = b.getAttribute("data-role");
    let val;
    let label;
    if (axis === "pan") {
      val = role === "lo" ? pmin : role === "hi" ? pmax : pcenter;
      label = (role === "lo" ? "左 " : role === "hi" ? "右 " : "居中 ") + val + "°";
    } else {
      val = role === "lo" ? tmin : role === "hi" ? tmax : tcenter;
      label = val < 0 ? "抬头 " + Math.abs(val) + "°" : val > 0 ? "低头 " + val + "°" : "垂直";
    }
    b.setAttribute("data-val", String(val));
    b.textContent = label;
  });
  for (const [id, lo, hi] of [["pan-slider", pmin, pmax], ["tilt-slider", tmin, tmax]]) {
    const el = $(id);
    if (!el) continue;
    el.min = lo; el.max = hi;
  }
  if (!servoDirty) {
    $("pan-slider").value = v.pan_deg;
    $("tilt-slider").value = v.tilt_deg;
  }
  $("oled-cur").textContent = "当前模式：" + mode;
  $("face-cur").textContent = "当前：" + boardFaceName(v.expression);
  document.querySelectorAll(".face-grid .btn").forEach((b) => {
    b.classList.toggle("active", b.getAttribute("data-face") === v.expression);
  });
  rr3TableSet($("ov-summary"), [
    ["5V 轨压", v.rail_mv + " mV · " + v.rail_tier + (v.rail_valid ? "" : " · 无效")],
    ["舵机 PWM", "水平 " + ppwm + "µs / 俯仰 " + tpwm + "µs"],
    ["音频输出", (v.audio_on ? "播放中" : "空闲") + " · 队列 " + v.audio_seq],
    ["TTS 统计", "已播 " + v.tts_played + " / 失败 " + v.tts_fail],
    ["舵机事件", "移动失败 " + v.move_fail_events + " · 绑定不匹配 " + v.binding_mismatch],
    ["自主扫摆", v.wander_on ? "开启" : "关闭"],
    ["队列帧", "已发 " + v.audio_sent + " / 丢弃 " + v.audio_dropped],
  ]);
  rr3TableSet($("state-rows"), [
    ["水平角", v.pan_deg + "°（行程 " + pmin + "–" + pmax + "）"],
    ["俯仰角", v.tilt_deg + "°（行程 " + tmin + "–" + tmax + "）"],
    ["PWM 回读", "水平 " + ppwm + "µs / 俯仰 " + tpwm + "µs"],
    ["屏幕模式", mode],
    ["当前表情", boardFaceName(v.expression) + "（" + v.expression + "）"],
    ["轨压 mV / 档", v.rail_mv + " / " + v.rail_tier],
    ["轨压有效", v.rail_valid ? "是" : "否"],
    ["绑定不匹配", v.binding_mismatch],
    ["移动失败", v.move_fail_events],
    ["自愈跳过", v.selfheal_skipped],
    ["音频在播", v.audio_on ? "是" : "否"],
    ["播报队列序号", v.audio_seq],
    ["已发/丢弃", v.audio_sent + "/" + v.audio_dropped],
    ["TTS 门", v.tts_gate ? "开" : "关"],
    ["已播/失败", v.tts_played + "/" + v.tts_fail],
    ["自主扫摆", v.wander_on ? "开" : "关"],
  ]);
  setMsg("state-msg", "状态已刷新（" + (v.rail_valid ? "轨压有效" : "轨压无效") + "）", true);
  if (typeof boardOledPreview === "function") boardOledPreview();
  if (debugUnlocked) boardRenderDebug();
}
async function boardStateOnce() {
  const v = await boardApi("/api/board/state");
  boardFails = 0;
  boardRenderState(v);
  return v;
}
function boardSchedule(delay) {
  if (boardPoll) clearTimeout(boardPoll);
  boardPoll = null;
  if (!boardAuthed) return;
  boardPoll = setTimeout(boardTick, delay);
}
function boardTick() {
  boardPoll = null;
  if (!boardAuthed || boardInFlight) return;
  boardInFlight = true;
  boardStateOnce().then(() => {
    boardInFlight = false;
    boardSchedule(BOARD_POLL_MS);
  }).catch((e) => {
    boardInFlight = false;
    boardFails += 1;
    const wait = boardBackoffNext(boardFails);
    $("side-dot").className = "dot bad";
    $("side-text").textContent = "连接异常";
    setMsg("state-msg", "状态拉取失败：" + e.message + "（" + Math.round(wait / 1000) + "s 后重试）", false);
    boardSchedule(wait);
  });
}
async function boardRefreshAll() {
  try { await boardStateOnce(); } catch (e) { setMsg("state-msg", "状态拉取失败：" + e.message, false); }
  try { await boardAuditLoad(); } catch (e) { setMsg("audit-msg", "审计拉取失败：" + e.message, false); }
  if (typeof boardCloudLoad === "function") boardCloudLoad();
  if (typeof boardWifiLoad === "function") boardWifiLoad();
}
async function boardCheckAuth() {
  try {
    const r = await rawFetch("/api/board/auth/status", { credentials: "same-origin" });
    const v = await r.json().catch(() => ({}));
    if (!v.authenticated) { boardShowLogin(""); return; }
    boardCsrf = v.csrf || "";
    boardCloud = !!v.cloud;
    boardAuthed = true;
    $("login").style.display = "none";
    $("app").hidden = false;
    $("logout").hidden = false;
    boardAfterAuth();
    boardSchedule(BOARD_POLL_MS);
  } catch (e) { boardShowLogin("无法连接板侧面板：" + e.message); }
}

// SPDX-License-Identifier: Apache-2.0
// board 载体动作面：舵机滑块/预设、OLED 全屏文字与状态屏、16 表情网格、云配置
// 简化表单、语音/播放/对话、诊断读取、开发者操作与分页初始化。
function confirm(text, opts) {
  return askConfirm(text, opts);
}
function boardSleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}
function boardEl(tag, text) {
  const e = document.createElement(tag);
  if (text !== undefined) e.textContent = text;
  return e;
}
async const BOARD_CLOUD_PATHS = ["/api/board/play","/api/board/cloud","/api/board/say","/api/board/stop","/api/board/dialog"];
async function boardReadback(ms) {
  if (ms) await boardSleep(ms);
  try {
    const v = await boardStateOnce();
    return "已回读 P" + v.pan_deg + "° T" + v.tilt_deg + "° · " + boardModeText(v);
  } catch (e) { return "回读暂不可得：" + e.message; }
}
async function boardExec(path, body, okMsg, msgId, opts) {
  try {
    const v = await boardWrite(path, body, opts);
    const note = await boardReadback(opts && opts.delayMs);
    boardAuditLoad().catch(() => {});
    setMsg(msgId, okMsg + "；" + note, true);
    return v;
  } catch (e) {
    setMsg(msgId, "操作失败：" + e.message, false);
    return null;
  }
}
async function boardAuditLoad() {
  const v = await boardApi("/api/board/audit");
  const items = Array.isArray(v.items) ? v.items : [];
  RR3Store.put("audit", items);
  const clock = (ts) => {
    const d = new Date(Number(ts) * 1000);
    return isNaN(d.getTime()) ? String(ts) : d.toLocaleTimeString("zh-CN", { hour12: false });
  };
  rr3TableSet($("audit-rows"), items.map((it) => [it.seq, clock(it.ts), it.event, it.ok ? "ok" : "拒"]));
  setMsg("audit-msg", "审计已刷新（" + items.length + " 条）", true);
  if (debugUnlocked) boardRenderDebug();
}
async function boardHealthLoad() {
  try {
    const v = await boardApi("/api/board/health");
    rr3TableSet($("health-rows"), Object.entries(v).map(([k, x]) => [k, boardVal(x)]));
    const deg = typeof rr3DegText === "function" ? rr3DegText(v.capabilities) : "";
    setMsg("health-msg", "健康已刷新" + (deg ? "（" + deg + "）" : ""), true);
  } catch (e) { setMsg("health-msg", "健康拉取失败：" + e.message, false); }
}
async function boardBindingsLoad() {
  try {
    const v = await boardApi("/api/board/bindings");
    const rows = v && typeof v === "object" ? Object.entries(v).map(([k, x]) => [k, boardVal(x)]) : [];
    rr3TableSet($("bindings-rows"), rows);
    setMsg("bindings-msg", "绑定已刷新（" + rows.length + " 项）", true);
  } catch (e) { setMsg("bindings-msg", "绑定拉取失败：" + e.message, false); }
}
function boardRenderDebug() {
  const raw = JSON.stringify({ state: boardState, audit: RR3Store.get("audit") || [] }, null, 2);
  $("debug-json").textContent = redactLine(raw);
}
async function boardDebugUnlock() {
  if (debugUnlocked) {
    debugUnlocked = false;
    $("debug-box").hidden = true;
    return;
  }
  const ok = await confirm("确认解锁开发者调试（显示已脱敏 raw JSON）？", { word: "确认" });
  if (!ok) return;
  debugUnlocked = true;
  $("debug-box").hidden = false;
  boardRenderDebug();
}
function boardClamp(v, lo, hi) {
  const n = Math.round(Number(v));
  if (!Number.isFinite(n)) return lo;
  return Math.max(lo, Math.min(hi, n));
}
function boardServoSet(pan, tilt) {
  const ps = $("pan-slider"), ts = $("tilt-slider");
  const p = boardClamp(pan, Number(ps.min), Number(ps.max));
  const t = boardClamp(tilt, Number(ts.min), Number(ts.max));
  ps.value = p; ts.value = t;
  servoDirty = true;
}
async function boardServoApply() {
  const p = Number($("pan-slider").value), t = Number($("tilt-slider").value);
  if (!Number.isInteger(p) || !Number.isInteger(t)) {
    setMsg("servo-msg", "水平/俯仰角度须为整数", false);
    return;
  }
  const v = await boardExec("/api/board/servo", { pan: p, tilt: t },
    "已受理目标角度：水平 " + p + "° / 俯仰 " + t + "°", "servo-msg", { delayMs: 700 });
  if (v) servoDirty = false;
}
function boardRenderOledExamples() {
  const box = $("oled-examples");
  box.textContent = "";
  for (const text of ["你好洛克", "正在思考中…", "网络已连接", "你好洛克\n外设底座已就绪"]) {
    const b = boardEl("button", text.replace(/\n/g, " / "));
    b.type = "button";
    b.className = "btn off secondary sm";
    b.addEventListener("click", () => {
      $("oled-text").value = text;
      boardOledCount();
    });
    box.appendChild(b);
  }
  boardOledPreview();
}
function boardOledPreview() {
  const box = $("oled-preview");
  if (!box) return;
  const v = $("oled-text") ? $("oled-text").value : "";
  const lines = (v || "你好洛克").split("\n").slice(0, 4);
  box.textContent = lines.join("\n");
}
function boardOledCount() {
  $("oled-count").textContent = String($("oled-text").value.length);
  boardOledPreview();
}
function boardUtf8Len(s) {
  if (typeof TextEncoder === "function") return new TextEncoder().encode(s).length;
  return unescape(encodeURIComponent(s)).length;
}
async function boardOledSend() {
  const text = $("oled-text").value.trim();
  if (!text) { setMsg("oled-msg", "请输入要显示的文字", false); return; }
  if (text.length > 64 || boardUtf8Len(text) > 192) {
    setMsg("oled-msg", "文字超限：最多 64 字符且 UTF-8 ≤192B", false);
    return;
  }
  if (/[\x00-\x09\x0b-\x1f\x7f]/.test(text)) {
    setMsg("oled-msg", "文字含不支持的控制字符（仅支持回车换行）", false);
    return;
  }
  await boardExec("/api/board/oled", { mode: "text", text, hold: !!$("oled-hold").checked },
    "文字已整屏上屏", "oled-msg", { delayMs: 120 });
}
async function boardOledStatus(msgId) {
  await boardExec("/api/board/oled", { mode: "status", hold: false },
    "已切换到姿态状态屏", msgId || "oled-msg", { delayMs: 120 });
}
async function boardOledCancel(msgId) {
  await boardExec("/api/board/oled", { mode: "cancel" },
    "已取消文字屏，恢复待机表情", msgId || "oled-msg", { delayMs: 120 });
}
function boardRenderFaceGrid() {
  const box = $("face-grid");
  box.textContent = "";
  for (const [id, name] of RR3_FACES) {
    const b = boardEl("button", name);
    b.type = "button";
    b.className = "btn";
    b.setAttribute("data-face", id);
    b.setAttribute("title", id);
    b.addEventListener("click", () => withBusy(b, () => boardFaceTrigger(id)));
    box.appendChild(b);
  }
}
async function boardFaceTrigger(id) {
  const hold = Number($("face-hold").value) || 0;
  const suffix = hold ? "（" + hold / 1000 + " 秒后回待机）" : "（保持）";
  await boardExec("/api/board/face", { expression: id, hold_ms: hold },
    "已触发表情：" + boardFaceName(id) + suffix, "face-msg", { delayMs: 120 });
}
function boardFileRead(id) {
  const f = $(id).files && $(id).files[0];
  return f ? f.arrayBuffer() : null;
}
let boardSayBusy = false;
let boardSayStop = false;
async function boardSayWait(d0, o0) {
  const end = Date.now() + 30000;
  while (Date.now() < end) {
    if (boardSayStop) return "stop";
    await boardSleep(350);
    let st;
    try { st = await boardStateOnce(); } catch (e) { continue; }
    if (Number(st.say_done || 0) > d0) return Number(st.say_ok || 0) > o0 ? "ok" : "fail";
  }
  return "timeout";
}
async function boardAudioSay(msgId) {
  if (boardSayBusy) return;
  const text = $("say-text").value.trim();
  const box = msgId || "audio-msg";
  if (!text) { setMsg("audio-msg", "请输入文本", false); return; }
  boardSayBusy = true;
  boardSayStop = false;
  try {
    let st = boardState;
    try { st = await boardStateOnce(); } catch (e) {}
    const d0 = Number((st && st.say_done) || 0), o0 = Number((st && st.say_ok) || 0);
    try { await boardWrite("/api/board/say", { text }, { timeoutMs: 8000 }); }
    catch (e) { setMsg(box, "朗读拒绝：" + e.message, false); return; }
    boardAuditLoad().catch(() => {});
    setMsg(box, "朗读合成播放中…", true);
    const v = await boardSayWait(d0, o0);
    const r = { ok: ["朗读完成", true], fail: ["朗读失败，请查云端配置或日志", false],
      stop: ["已停止朗读", true], timeout: ["朗读仍在处理中，可点击停止", true] }[v];
    setMsg(box, r[0], r[1]);
  } finally { boardSayBusy = false; }
}
async function boardAudioStop(msgId) {
  boardSayStop = true;
  await boardExec("/api/board/stop", {}, "已发送停止播报", msgId || "audio-msg", { delayMs: 200 });
}
async function boardAudioFile(path, fileId, msgId) {
  const raw = await boardFileRead(fileId);
  if (!raw) { setMsg(msgId, "请先选择音频文件", false); return; }
  await boardExec(path, raw, "已上传并提交播放", msgId, { raw: true, timeoutMs: 30000, delayMs: 300 });
}
async function boardRendered() {
  boardRenderOledExamples();
  boardRenderFaceGrid();
  boardRenderCatalog();
}
function boardRenderCatalog() {
  const rows = (typeof RR3_BOARD_CATALOG !== "undefined" ? RR3_BOARD_CATALOG : [])
    .map((e) => [e.id, e.method, e.path, e.title || e.label]);
  rr3TableSet($("cat-rows"), rows);
}
async function boardReboot() {
  const ok = await confirm("确认重启板子？当前会话会断开，重启后需重新连接。", { word: dangerWord("high") });
  if (!ok) return;
  try {
    await boardWrite("/api/board/reboot", {});
    boardAuditLoad().catch(() => {});
    setMsg("dev-msg", "已发送重启指令，板子即将断开重启，请稍后刷新页面重连。", true);
  } catch (e) { setMsg("dev-msg", "重启请求失败：" + e.message, false); }
}
function boardAfterAuth() {
  if ($("chip-cloud")) $("chip-cloud").textContent = boardCloud ? "云端：可用" : "云端：未启用";
  boardRefreshAll();
}
function boardResetUi() {
  $("debug-box").hidden = true;
  $("debug-json").textContent = "";
  $("wifi-pass").value = "";
  $("wifi-pass").type = "password";
  $("wifi-pass-toggle").textContent = "显示";
  $("cloud-key").value = "";
  $("cloud-llm-key").value = "";
  $("cloud-key-state").textContent = "";
  $("cloud-llm-key-state").textContent = "";
  if (!boardCloud) { boardCloudUnsupported(); setMsg("audio-msg", "该板型不支持云能力", false); }
}
function boardInit() {
  boardApplyTheme();
  boardSetMode("user");
  $("theme-btn").addEventListener("click", boardCycleTheme);
  $("mode-user").addEventListener("click", () => boardSetMode("user"));
  $("mode-dev").addEventListener("click", () => boardSetMode("dev"));
  if (window.matchMedia) {
    const mq = window.matchMedia("(prefers-color-scheme: dark)");
    if (mq.addEventListener) mq.addEventListener("change", () => { if (boardTheme === "auto") boardApplyTheme(); });
  }
  document.querySelectorAll(".tab-btn").forEach((b) => {
    b.addEventListener("click", () => boardSetTab(b.getAttribute("data-tab")));
  });
  document.querySelectorAll("[data-goto]").forEach((b) => {
    b.addEventListener("click", () => boardSetTab(b.getAttribute("data-goto")));
  });
  $("login-form").addEventListener("submit", (ev) => {
    ev.preventDefault();
    withBusy(null, boardLogin);
  });
  $("logout").addEventListener("click", (ev) => withBusy($("logout"), boardLogout));
  $("ov-center").addEventListener("click", (ev) => withBusy(ev.target, async () => {
    const [p, t] = boardServoCenterTargets();
    boardServoSet(p, t);
    await boardServoApply();
  }));
  $("ov-stop").addEventListener("click", (ev) => withBusy(ev.target, () => boardAudioStop("ov-msg")));
  $("ov-status-screen").addEventListener("click", (ev) => withBusy(ev.target, () => boardOledStatus("ov-msg")));
  $("pan-slider").addEventListener("input", () => boardServoSet($("pan-slider").value, $("tilt-slider").value));
  $("tilt-slider").addEventListener("input", () => boardServoSet($("pan-slider").value, $("tilt-slider").value));
  document.querySelectorAll("[data-axis]").forEach((b) => {
    b.addEventListener("click", (ev) => withBusy(ev.target, async () => {
      const val = b.getAttribute("data-val");
      if (!val) return;
      if (b.getAttribute("data-axis") === "pan") boardServoSet(val, $("tilt-slider").value);
      else boardServoSet($("pan-slider").value, val);
      await boardServoApply();
    }));
  });
  $("servo-apply").addEventListener("click", (ev) => withBusy(ev.target, boardServoApply));
  $("servo-center").addEventListener("click", (ev) => withBusy(ev.target, async () => {
    const [p, t] = boardServoCenterTargets();
    boardServoSet(p, t);
    await boardServoApply();
  }));
  $("oled-text").addEventListener("input", boardOledCount);
  $("oled-send").addEventListener("click", (ev) => withBusy(ev.target, boardOledSend));
  $("oled-status").addEventListener("click", (ev) => withBusy(ev.target, () => boardOledStatus("oled-msg")));
  $("oled-cancel").addEventListener("click", (ev) => withBusy(ev.target, () => boardOledCancel("oled-msg")));
  $("wifi-form").addEventListener("submit", (ev) => {
    ev.preventDefault();
    withBusy(ev.submitter || null, boardWifiSubmit);
  });
  $("cloud-tts-save").addEventListener("click", (ev) => withBusy(ev.target, boardCloudSaveTts));
  $("cloud-llm-save").addEventListener("click", (ev) => withBusy(ev.target, boardCloudSaveLlm));
  $("cloud-reload").addEventListener("click", (ev) => withBusy(ev.target, boardCloudLoad));
  $("wifi-refresh").addEventListener("click", (ev) => withBusy(ev.target, boardWifiLoad));
  $("wifi-pass-toggle").addEventListener("click", boardWifiPassToggle);
  document.querySelectorAll("[data-cloud-preset]").forEach((b) => {
    b.addEventListener("click", () => {
      const u = b.getAttribute("data-cloud-base") || "";
      const l = b.getAttribute("data-llm-base") || "";
      if ($("cloud-base") && u) $("cloud-base").value = u;
      if ($("cloud-llm-base") && l) $("cloud-llm-base").value = l;
      setMsg("cloud-msg", "已填入 OpenAI 兼容格式，请补全模型、音色与 Key 后保存。", true);
    });
  });
  $("say-btn").addEventListener("click", (ev) => withBusy(ev.target, () => boardAudioSay("audio-msg")));
  $("stop-btn").addEventListener("click", (ev) => withBusy(ev.target, () => boardAudioStop("audio-msg")));
  $("play-btn").addEventListener("click", (ev) => withBusy(ev.target, () => boardAudioFile("/api/board/play", "play-file", "play-msg")));
  $("dialog-btn").addEventListener("click", (ev) => withBusy(ev.target, () => boardAudioFile("/api/board/dialog", "dialog-file", "dialog-msg")));
  $("btn-state").addEventListener("click", (ev) => withBusy(ev.target, async () => {
    try { await boardStateOnce(); setMsg("diag-state-msg", "状态已刷新", true); }
    catch (e) { setMsg("diag-state-msg", "状态拉取失败：" + e.message, false); }
  }));
  $("btn-health").addEventListener("click", (ev) => withBusy(ev.target, boardHealthLoad));
  $("btn-bindings").addEventListener("click", (ev) => withBusy(ev.target, boardBindingsLoad));
  $("btn-audit").addEventListener("click", (ev) => withBusy(ev.target, boardAuditLoad));
  $("btn-reboot").addEventListener("click", (ev) => withBusy(ev.target, boardReboot));
  $("debug-unlock").addEventListener("click", (ev) => withBusy(ev.target, boardDebugUnlock));
  if (typeof document.addEventListener === "function") {
    document.addEventListener("visibilitychange", () => {
      if (document.hidden) {
        if (boardPoll) { clearTimeout(boardPoll); boardPoll = null; }
      } else if (boardAuthed && !boardPoll) boardSchedule(0);
    });
  }
  boardRendered();
  boardCheckAuth();
}
boardInit();

// 配网记录与云端模型配置动作。
async function boardWifiLoad() {
  try {
    const v = await boardApi("/api/board/wifi");
    const cur = v.current || "";
    const hist = Array.isArray(v.history) ? v.history : [];
    const curEl = $("wifi-current");
    if (curEl) {
      curEl.textContent = "";
      const add = (cls, text) => {
        const row = boardEl("div", "");
        row.className = "wifi-row";
        const dot = boardEl("span", "");
        dot.className = "dot " + (cls ? "on" : "");
        row.appendChild(dot);
        row.appendChild(boardEl("span", text));
        curEl.appendChild(row);
      };
      add(!!v.sta_connected, v.sta_connected
        ? "局域网已连接：" + (cur || "WiFi") + " · IP " + v.sta_ip
        : (cur ? "已保存 WiFi：" + cur + "（STA 未连接）" : "未配置 WiFi"));
      add(!!v.ap_ip, "配网热点：" + (v.ap_ssid || "RR3-BOARD") + (v.ap_ip ? " · IP " + v.ap_ip : ""));
      if (v.sta_ip) {
        const tip = boardEl("div", "同一 WiFi 访问地址：" + v.sta_ip + "（端口 80）");
        tip.className = "hint";
        curEl.appendChild(tip);
      }
    }
    const box = $("wifi-history");
    if (box) {
      box.textContent = "";
      if (!hist.length) {
        const empty = boardEl("div", "暂无历史记录；保存配网成功后会保留 WiFi 名称。");
        empty.className = "hint";
        box.appendChild(empty);
      }
      for (const ssid of hist) {
        const b = boardEl("button", "");
        b.type = "button";
        b.className = "list-row net-item";
        const span = boardEl("span", "");
        const name = boardEl("b", ssid);
        const sub = boardEl("small", ssid === cur ? "当前配置 · 点击填入" : "点击填入名称");
        span.appendChild(name);
        span.appendChild(sub);
        const arrow = boardEl("i", "›");
        b.appendChild(span);
        b.appendChild(arrow);
        b.addEventListener("click", () => {
          if ($("wifi-ssid")) $("wifi-ssid").value = ssid;
          if ($("wifi-pass")) { $("wifi-pass").value = ""; $("wifi-pass").focus(); }
          setMsg("wifi-msg", "已选择 " + ssid + "，请补充密码后连接", true);
        });
        box.appendChild(b);
      }
    }
  } catch (e) {
    if ($("wifi-current")) $("wifi-current").textContent = "读取配网记录失败：" + e.message;
  }
}
function boardWifiPassToggle() {
  const el = $("wifi-pass"), btn = $("wifi-pass-toggle");
  if (!el || !btn) return;
  const show = el.type === "password";
  el.type = show ? "text" : "password";
  btn.textContent = show ? "隐藏" : "显示";
}
async function boardWifiSubmit() {
  const ssid = $("wifi-ssid").value.trim();
  const pass = $("wifi-pass").value;
  if (!ssid) { setMsg("wifi-msg", "请输入 WiFi 名称 SSID", false); return; }
  if (boardUtf8Len(ssid) > 32) { setMsg("wifi-msg", "SSID 最长 32 字节", false); return; }
  if (pass && (pass.length < 8 || pass.length > 64)) {
    setMsg("wifi-msg", "密码需 8–64 位；开放网络请留空", false);
    return;
  }
  const ok = await confirm("确认写入 WiFi 凭据并重连？新连接失败会自动回滚旧凭据。", { word: dangerWord("medium") });
  if (!ok) return;
  try {
    const v = await boardWrite("/api/board/wifi", { ssid, pass }, { timeoutMs: 40000 });
    $("wifi-pass").value = "";
    const text = v.connected
      ? "已连接新 WiFi（若板子切到新网络，请用新 IP 或重新连热点访问）"
      : (v.reverted ? "新凭据未连上，已自动回滚旧凭据" : "未连接（阶段 stage=" + v.stage + "）");
    setMsg("wifi-msg", text, !!v.connected);
    boardAuditLoad().catch(() => {});
    await boardWifiLoad();
    await boardReadback(200);
  } catch (e) {
    setMsg("wifi-msg", "配网失败：" + e.message, false);
  }
}
function boardNormUrl(s) {
  let v = String(s || "").trim();
  if (!v) return "";
  if (v.indexOf("://") < 0) v = BOARD_HR + v;
  return v.replace(/\/+$/, "");
}


function boardCloudUnsupported() {
  $("cloud-unsupported").hidden = false;
  $("cloud-state").textContent = "未启用";
  if ($("chip-cloud")) $("chip-cloud").textContent = "云端：未启用";
  $("cloud-tts-save").disabled = true;
  $("cloud-llm-save").disabled = true;
  $("cloud-reload").disabled = true;
}
async function boardCloudLoad() {
  if (!boardCloud) { boardCloudUnsupported(); return; }
  $("cloud-unsupported").hidden = true;
  $("cloud-tts-save").disabled = false;
  $("cloud-llm-save").disabled = false;
  $("cloud-reload").disabled = false;
  try {
    const v = await boardApi("/api/board/cloud");
    $("cloud-base").value = v.base || "";
    $("cloud-model").value = v.model || "";
    $("cloud-voice").value = v.voice || "";
    $("cloud-asr").value = v.asr_model || "";
    $("cloud-llm").value = v.llm_model || "";
    $("cloud-llm-base").value = v.llm_base || "";
    $("cloud-key").value = "";
    $("cloud-llm-key").value = "";
    $("cloud-key-state").textContent = v.key_set ? "已配置（留空保留）" : "未配置";
    $("cloud-llm-key-state").textContent = v.llm_key_set ? "已配置（留空保留）" : "未配置";
    $("cloud-key").placeholder = v.key_set ? "已配置，留空保留" : "填写音频服务 Key";
    $("cloud-llm-key").placeholder = v.llm_key_set ? "已配置，留空保留" : "留空回退音频 Key";
    const any = !!(v.base || v.llm_model);
    $("cloud-state").textContent = any ? "已配置 · 本地持久化" : "未配置";
    if ($("chip-cloud")) $("chip-cloud").textContent = any ? "云端：已配置" : "云端：未配置";
    if ($("cloud-summary")) {
      $("cloud-summary").textContent = any
        ? "TTS " + (v.base || "-") + " / " + (v.model || "-") + " / " + (v.voice || "-")
          + (v.asr_model ? " / ASR " + v.asr_model : "")
          + (v.key_set ? " · Key已设" : " · Key未设")
          + "；LLM " + (v.llm_base || "同音频") + " / " + (v.llm_model || "-")
          + (v.llm_key_set ? " · Key已设" : " · Key未设")
        : "未配置云模型；TTS/ASR 与 LLM 可独立配置。";
    }
    setMsg("cloud-msg", any ? "已读取本地保存的云配置" : "尚未保存云配置", any);
  } catch (e) {
    setMsg("cloud-msg", "云配置读取失败：" + e.message + "（可直接填写并保存）", false);
  }
}
async function boardCloudSaveTts() {
  if (!boardCloud) { setMsg("cloud-tts-msg", "当前固件未启用云能力", false); return; }
  const base = boardNormUrl($("cloud-base").value);
  const model = $("cloud-model").value.trim();
  const voice = $("cloud-voice").value.trim();
  if (!base || !model || !voice) {
    setMsg("cloud-tts-msg", "请先填写音频 Base URL、TTS 模型、音色", false);
    return;
  }
  const body = { base, model, voice };
  const key = $("cloud-key").value.trim();
  if (key) body.key = key;
  const asr = $("cloud-asr").value.trim();
  if (asr) body.asr_model = asr;
  const ok = await confirm("确认保存 TTS/ASR 配置到板侧 NVS？", { word: dangerWord("medium") });
  if (!ok) return;
  try {
    await boardWrite("/api/board/cloud", body);
    await boardCloudLoad();
    setMsg("cloud-tts-msg", "已保存 TTS/ASR 配置，可到「语音播放」试听云朗读。", true);
    boardAuditLoad().catch(() => {});
  } catch (e) {
    setMsg("cloud-tts-msg", "保存失败：" + e.message, false);
  }
}
async function boardCloudSaveLlm() {
  if (!boardCloud) { setMsg("cloud-llm-msg", "当前固件未启用云能力", false); return; }
  const llm = $("cloud-llm").value.trim();
  if (!llm) { setMsg("cloud-llm-msg", "请填写 LLM 模型", false); return; }
  const body = { llm_model: llm };
  const llmRaw = $("cloud-llm-base").value.trim();
  if (llmRaw) body.llm_base = boardNormUrl(llmRaw);
  const llmKey = $("cloud-llm-key").value.trim();
  if (llmKey) body.llm_key = llmKey;
  const ok = await confirm("确认保存 LLM 配置到板侧 NVS？", { word: dangerWord("medium") });
  if (!ok) return;
  try {
    await boardWrite("/api/board/cloud", body);
    await boardCloudLoad();
    setMsg("cloud-llm-msg", "已保存 LLM 独立配置。", true);
    boardAuditLoad().catch(() => {});
  } catch (e) {
    setMsg("cloud-llm-msg", "保存失败：" + e.message, false);
  }
}
