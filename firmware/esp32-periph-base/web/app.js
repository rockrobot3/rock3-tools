"use strict";
// SPDX-License-Identifier: Apache-2.0
// 由 shared/ + 载体源确定性拼接生成（改源后运行 panel-frontend-build.py --write）
// 只编入 carrier=board 目录条目（18 条）
const RR3_BOARD_CATALOG = [{"id":"board.sys.index","group":"board","label":"板侧首页","carrier":"board","method":"GET","path":"/","kind":"static","applies":"","covers":["panel"],"schema":"board.index.v1","widget":"console","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧首页","page":"overview","desc":"板侧首页（board/static）","impact":"只读","order":1},{"id":"board.sys.state","group":"board","label":"板侧运行态","carrier":"board","method":"GET","path":"/api/board/state","kind":"read","applies":"","covers":["health"],"schema":"board.state.v1","widget":"status","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧运行态","page":"overview","desc":"板侧运行态（board/read）","impact":"只读","order":2},{"id":"board.sys.health","group":"board","label":"板侧健康","carrier":"board","method":"GET","path":"/api/board/health","kind":"read","applies":"","covers":["health"],"schema":"board.health.v1","widget":"status","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧健康","page":"overview","desc":"板侧健康（board/read）","impact":"只读","order":3},{"id":"board.sys.bindings","group":"board","label":"板侧绑定","carrier":"board","method":"GET","path":"/api/board/bindings","kind":"read","applies":"","covers":["wiring"],"schema":"board.bindings.v1","widget":"table","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧绑定","page":"overview","desc":"板侧绑定（board/read）","impact":"只读","order":4},{"id":"board.cfg.wifi","group":"board","label":"板侧 WiFi 写入","carrier":"board","method":"POST","path":"/api/board/wifi","kind":"write","applies":"live","covers":["wifi"],"schema":"board.wifi.v1","widget":"form","danger":"medium","confirm":"required","verify":"/api/board/state","audit":"board.wifi","cas":"none","audience":"both","title":"板侧 WiFi 写入","page":"overview","desc":"板侧 WiFi 写入（board/write）","impact":"写配置","order":5},{"id":"board.act.reboot","group":"board","label":"板侧重启","carrier":"board","method":"POST","path":"/api/board/reboot","kind":"action","applies":"","covers":["reboot"],"schema":"board.reboot.v1","widget":"action","danger":"high","confirm":"required","verify":"/api/board/state","audit":"board.reboot","cas":"none","audience":"both","title":"板侧重启","page":"overview","desc":"板侧重启（board/action）","impact":"动作","order":6},{"id":"board.act.oled","group":"board","label":"板侧 OLED 提示","carrier":"board","method":"POST","path":"/api/board/oled","kind":"action","applies":"","covers":["oled"],"schema":"board.oled.v1","widget":"action","danger":"low","confirm":"required","verify":"/api/board/state","audit":"board.oled","cas":"none","audience":"both","title":"板侧 OLED 提示","page":"overview","desc":"板侧 OLED 提示（board/action）","impact":"动作","order":7},{"id":"board.act.play","group":"board","label":"板侧本地播放","carrier":"board","method":"POST","path":"/api/board/play","kind":"action","applies":"","covers":["speaker"],"schema":"board.play.v1","widget":"action","danger":"low","confirm":"required","verify":"/api/board/state","audit":"board.play","cas":"none","audience":"both","title":"板侧本地播放","page":"overview","desc":"板侧本地播放（board/action）","impact":"动作","order":8},{"id":"board.cfg.cloud","group":"board","label":"板侧云 TTS 配置","carrier":"board","method":"POST","path":"/api/board/cloud","kind":"write","applies":"","covers":["cloud"],"schema":"board.cloud.v1","widget":"form","danger":"medium","confirm":"required","verify":"/api/board/state","audit":"board.cloud","cas":"none","audience":"both","title":"板侧云 TTS 配置","page":"overview","desc":"板侧云 TTS 配置（board/write）","impact":"写配置","order":9},{"id":"board.act.say","group":"board","label":"板侧云朗读","carrier":"board","method":"POST","path":"/api/board/say","kind":"action","applies":"","covers":["speaker","cloud"],"schema":"board.say.v1","widget":"action","danger":"low","confirm":"required","verify":"/api/board/state","audit":"board.say","cas":"none","audience":"both","title":"板侧云朗读","page":"overview","desc":"板侧云朗读（board/action）","impact":"动作","order":10},{"id":"board.act.stop","group":"board","label":"板侧停止播报","carrier":"board","method":"POST","path":"/api/board/stop","kind":"action","applies":"","covers":["speaker","dialog"],"schema":"board.stop.v1","widget":"action","danger":"low","confirm":"required","verify":"/api/board/state","audit":"board.stop","cas":"none","audience":"both","title":"板侧停止播报","page":"overview","desc":"板侧停止播报（board/action）","impact":"动作","order":11},{"id":"board.act.dialog","group":"board","label":"板侧对话轮触发","carrier":"board","method":"POST","path":"/api/board/dialog","kind":"action","applies":"","covers":["dialog"],"schema":"board.dialog.v1","widget":"action","danger":"low","confirm":"required","verify":"/api/board/state","audit":"board.dialog","cas":"none","audience":"both","title":"板侧对话轮触发","page":"overview","desc":"板侧对话轮触发（board/action）","impact":"动作","order":12},{"id":"board.sys.js","group":"board","label":"板侧脚本","carrier":"board","method":"GET","path":"/app.js","kind":"static","applies":"","covers":["panel"],"schema":"board.asset.v1","widget":"console","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧脚本","page":"overview","desc":"板侧面板脚本（共享源 board 载体构建产物）","impact":"只读","order":13},{"id":"board.sys.css","group":"board","label":"板侧样式","carrier":"board","method":"GET","path":"/app.css","kind":"static","applies":"","covers":["panel"],"schema":"board.asset.v1","widget":"console","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧样式","page":"overview","desc":"板侧面板样式（共享源 board 载体构建产物）","impact":"只读","order":14},{"id":"board.auth.status","group":"board","label":"板侧会话状态","carrier":"board","method":"GET","path":"/api/board/auth/status","kind":"auth","applies":"","covers":["auth"],"schema":"board.auth.v1","widget":"status","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧会话状态","page":"overview","desc":"板侧会话态与能力读面（authenticated/csrf/cloud）","impact":"只读","order":15},{"id":"board.auth.login","group":"board","label":"板侧令牌登录","carrier":"board","method":"POST","path":"/api/board/auth/login","kind":"auth","applies":"","covers":["auth"],"schema":"board.auth.v1","widget":"form","danger":"low","confirm":"none","verify":"","audit":"board.auth.login","cas":"none","audience":"both","title":"板侧令牌登录","page":"overview","desc":"令牌登录换 HttpOnly 会话与内存 CSRF（限速锁定不绕过）","impact":"登录","order":16},{"id":"board.auth.logout","group":"board","label":"板侧会话注销","carrier":"board","method":"POST","path":"/api/board/auth/logout","kind":"auth","applies":"","covers":["auth"],"schema":"board.auth.v1","widget":"action","danger":"low","confirm":"none","verify":"","audit":"board.auth.logout","cas":"none","audience":"both","title":"板侧会话注销","page":"overview","desc":"清会话 Cookie 并注销服务端会话","impact":"登录","order":17},{"id":"board.sys.audit","group":"board","label":"板侧审计环","carrier":"board","method":"GET","path":"/api/board/audit","kind":"read","applies":"","covers":["audit"],"schema":"board.audit.v1","widget":"log","danger":"low","confirm":"none","verify":"","audit":"","cas":"none","audience":"both","title":"板侧审计环","page":"overview","desc":"板侧有界审计环只读回放（最近 12 条）","impact":"只读","order":18}];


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
// board 载体核心（R4-e）：令牌登录换 HttpOnly 会话（CSRF 仅存内存）、状态单请求
// 退避（inFlight 防重入）、审计/健康/绑定按需读取、raw JSON 仅开发者解锁后展示。
let boardCsrf = "";
let boardCloud = false;
let boardAuthed = false;
let boardPoll = null;
let boardInFlight = false;
let boardFails = 0;
let debugUnlocked = false;
let boardState = null;
const BOARD_POLL_MS = 2000;
const BOARD_POLL_MAX_MS = 30000;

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
    $("login").style.display = "none";
    $("app").hidden = false;
    $("logout").hidden = false;
    boardRenderActions();
    await boardRefreshAll();
    boardSchedule(BOARD_POLL_MS);
  } catch (e) { setMsg("login-msg", "登录失败：" + e.message, false); }
}
async function boardLogout() {
  try { await boardWrite("/api/board/auth/logout", {}); } catch (e) {}
  boardStop();
  boardCsrf = "";
  boardCloud = false;
  debugUnlocked = false;
  $("debug-box").hidden = true;
  $("debug-json").textContent = "";
  $("wifi-pass").value = "";
  boardShowLogin("");
}
function boardRenderState(v) {
  rr3TableSet($("state-rows"), [
    ["水平角", v.pan_deg], ["俯仰角", v.tilt_deg],
    ["轨压 mV", v.rail_mv], ["轨压档", v.rail_tier],
    ["轨压有效", v.rail_valid ? "是" : "否"],
    ["绑定不匹配", v.binding_mismatch],
    ["移动失败", v.move_fail_events],
    ["自愈跳过", v.selfheal_skipped],
    ["音频在播", v.audio_on ? "是" : "否"],
    ["播报队列", v.audio_seq],
    ["已发/丢弃", v.audio_sent + "/" + v.audio_dropped],
    ["TTS 门", v.tts_gate ? "开" : "关"],
    ["已播/失败", v.tts_played + "/" + v.tts_fail],
    ["表情/帧模式", (v.expr_mode ? "表情" : "—") + "/" + (v.frame_mode ? "帧" : "—")],
    ["自主扫摆", v.wander_on ? "开" : "关"],
  ]);
  setMsg("state-msg", "状态已刷新（" + (v.rail_valid ? "轨压有效" : "轨压无效") + "）", true);
  if (debugUnlocked) boardRenderDebug();
}
async function boardStateOnce() {
  const v = await boardApi("/api/board/state");
  boardState = v;
  RR3Store.put("state", v);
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
    setMsg("state-msg", "状态拉取失败：" + e.message + "（" + Math.round(wait / 1000) + "s 后重试）", false);
    boardSchedule(wait);
  });
}
async function boardAuditLoad() {
  const v = await boardApi("/api/board/audit");
  const items = Array.isArray(v.items) ? v.items : [];
  RR3Store.put("audit", items);
  rr3TableSet($("audit-rows"), items.map((it) => [
    it.seq, it.ts, it.event, it.ok ? "ok" : "拒",
  ]));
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
async function boardRefreshAll() {
  try { await boardStateOnce(); } catch (e) { setMsg("state-msg", "状态拉取失败：" + e.message, false); }
  try { await boardAuditLoad(); } catch (e) { setMsg("audit-msg", "审计拉取失败：" + e.message, false); }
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
    boardRenderActions();
    await boardRefreshAll();
    boardSchedule(BOARD_POLL_MS);
  } catch (e) { boardShowLogin(""); }
}
function boardInit() {
  $("login-form").addEventListener("submit", (ev) => {
    ev.preventDefault();
    withBusy(null, boardLogin);
  });
  $("logout").addEventListener("click", () => withBusy($("logout"), boardLogout));
  $("btn-health").addEventListener("click", (ev) => withBusy(ev.target, boardHealthLoad));
  $("btn-bindings").addEventListener("click", (ev) => withBusy(ev.target, boardBindingsLoad));
  $("debug-unlock").addEventListener("click", (ev) => withBusy(ev.target, boardDebugUnlock));
  $("wifi-form").addEventListener("submit", (ev) => {
    ev.preventDefault();
    withBusy(ev.submitter || null, boardWifiSubmit);
  });
  if (typeof document.addEventListener === "function") {
    document.addEventListener("visibilitychange", () => {
      if (document.hidden) {
        if (boardPoll) { clearTimeout(boardPoll); boardPoll = null; }
      } else if (boardAuthed && !boardPoll) boardSchedule(0);
    });
  }
  boardCheckAuth();
}
boardInit();

// SPDX-License-Identifier: Apache-2.0
// board 载体动作面（R4-e）：按 carrier=board 目录渲染入口；classic 裁剪能力如实
// 点名不支持（不隐藏冒充）；所有写/动作走确认弹窗 + CSRF + 回读 + 审计刷新。
const BOARD_CLOUD_PATHS = [
  "/api/board/play", "/api/board/cloud", "/api/board/say",
  "/api/board/stop", "/api/board/dialog",
];
function confirm(text, opts) {
  return askConfirm(text, opts);
}
function boardEntrySupported(path) {
  return !BOARD_CLOUD_PATHS.includes(path) || boardCloud;
}
function boardEl(tag, text) {
  const e = document.createElement(tag);
  if (text !== undefined) e.textContent = text;
  return e;
}
function boardInput(id, placeholder, type) {
  const i = document.createElement("input");
  i.id = id;
  i.placeholder = placeholder;
  i.setAttribute("aria-label", placeholder);
  if (type) i.type = type;
  i.autocomplete = "off";
  return i;
}
function boardButton(text, fn) {
  const b = document.createElement("button");
  b.className = "btn";
  b.type = "button";
  b.textContent = text;
  b.addEventListener("click", () => withBusy(b, fn));
  return b;
}
function boardCard(title, nodes) {
  const card = boardEl("div");
  card.className = "card";
  card.appendChild(boardEl("h2", title));
  for (const n of nodes) card.appendChild(n);
  return card;
}
function boardMarkUnsupported(label, path) {
  const p = boardEl("p", "该板型不支持：" + label + "（" + path + "；classic 裁剪无云/播放能力）");
  $("unsupported").appendChild(p);
}
async function boardReadback() {
  try {
    await boardStateOnce();
    return "回读 /api/board/state 一致";
  } catch (e) {
    return "回读暂不可得：" + e.message;
  }
}
async function boardAction(path, body, label, danger, opts) {
  const ok = await confirm("确认执行「" + label + "」？", { word: dangerWord(danger) });
  if (!ok) return null;
  try {
    const v = await boardWrite(path, body, opts);
    await boardAuditLoad();
    const note = await boardReadback();
    setMsg("action-msg", "已执行：" + label + "；" + note, true);
    return v;
  } catch (e) {
    setMsg("action-msg", "失败：" + label + "：" + e.message, false);
    return null;
  }
}
async function boardWifiSubmit() {
  const ssid = $("wifi-ssid").value.trim();
  const pass = $("wifi-pass").value;
  if (!ssid) { setMsg("wifi-msg", "请输入 SSID", false); return; }
  const ok = await confirm("确认写入 WiFi 凭据并重连？", { word: dangerWord("medium") });
  if (!ok) return;
  try {
    const v = await boardWrite("/api/board/wifi", { ssid, pass });
    $("wifi-pass").value = "";
    const text = v.connected
      ? "已连接新 WiFi（旧会话可能断开，请用新 IP 重访）"
      : (v.reverted ? "新凭据未连上，已回滚旧凭据" : "未连接（stage=" + v.stage + "）");
    setMsg("wifi-msg", text, !!v.connected);
    await boardAuditLoad();
    await boardReadback();
  } catch (e) {
    setMsg("wifi-msg", "配网失败：" + e.message, false);
  }
}
function boardOledCard() {
  const input = boardInput("oled-text", "ASCII 提示文本（≤63B）");
  const hold = document.createElement("input");
  hold.id = "oled-hold";
  hold.type = "checkbox";
  hold.setAttribute("aria-label", "保持提示");
  const btn = boardButton("OLED 上屏", () => {
    const text = input.value.trim();
    if (!text) { setMsg("action-msg", "请输入 OLED 文本", false); return; }
    return boardAction("/api/board/oled", { text, hold: !!hold.checked }, "OLED 提示", "low");
  });
  return boardCard("OLED 提示", [input, hold, boardEl("span", " 保持提示"), btn]);
}
function boardRebootCard() {
  return boardCard("板侧重启", [
    boardButton("重启板子", () => boardAction("/api/board/reboot", {}, "重启板子", "high")),
  ]);
}
function boardPlayCard() {
  const file = document.createElement("input");
  file.id = "play-file";
  file.type = "file";
  file.accept = "audio/*";
  const btn = boardButton("上传并播放", async () => {
    const f = file.files && file.files[0];
    if (!f) { setMsg("action-msg", "请先选择 WAV/PCM 文件", false); return; }
    const raw = await f.arrayBuffer();
    return boardAction("/api/board/play", raw, "本地播放", "low", { raw: true, timeoutMs: 30000 });
  });
  return boardCard("本地播放（WAV/PCM）", [file, btn]);
}
function boardCloudCard() {
  const base = boardInput("cloud-base", "Base URL");
  const model = boardInput("cloud-model", "TTS 模型");
  const voice = boardInput("cloud-voice", "音色");
  const key = boardInput("cloud-key", "API Key（可选，留空保留旧值）", "password");
  const btn = boardButton("保存云配置", () => {
    const body = { base: base.value.trim(), model: model.value.trim(), voice: voice.value.trim() };
    if (key.value) body.key = key.value;
    return boardAction("/api/board/cloud", body, "云 TTS 配置", "medium");
  });
  return boardCard("云 TTS 配置", [base, model, voice, key, btn]);
}
function boardSayCard() {
  const input = boardInput("say-text", "朗读文本");
  const btn = boardButton("云朗读", () => {
    const text = input.value.trim();
    if (!text) { setMsg("action-msg", "请输入朗读文本", false); return; }
    return boardAction("/api/board/say", { text }, "云朗读", "low");
  });
  return boardCard("云朗读", [input, btn]);
}
function boardStopCard() {
  return boardCard("播报控制", [
    boardButton("停止播报", () => boardAction("/api/board/stop", {}, "停止播报", "low")),
  ]);
}
function boardDialogCard() {
  const file = document.createElement("input");
  file.id = "dialog-file";
  file.type = "file";
  file.accept = "audio/*";
  const btn = boardButton("触发对话一轮", async () => {
    const f = file.files && file.files[0];
    if (!f) { setMsg("action-msg", "请先选择 16k mono WAV/PCM", false); return; }
    const raw = await f.arrayBuffer();
    return boardAction("/api/board/dialog", raw, "对话轮触发", "low", { raw: true, timeoutMs: 30000 });
  });
  return boardCard("对话一轮（16k mono WAV/PCM）", [file, btn]);
}
function boardActionCards() {
  return {
    "/api/board/oled": boardOledCard,
    "/api/board/reboot": boardRebootCard,
    "/api/board/play": boardPlayCard,
    "/api/board/cloud": boardCloudCard,
    "/api/board/say": boardSayCard,
    "/api/board/stop": boardStopCard,
    "/api/board/dialog": boardDialogCard,
  };
}
function boardRenderActions() {
  const box = $("actions");
  const uns = $("unsupported");
  box.textContent = "";
  uns.textContent = "";
  const cards = boardActionCards();
  const entries = (typeof RR3_BOARD_CATALOG !== "undefined" ? RR3_BOARD_CATALOG : [])
    .filter((e) => e && (e.kind === "action" || e.kind === "write"))
    .sort((a, b) => (a.order || 0) - (b.order || 0));
  for (const e of entries) {
    if (e.path === "/api/board/wifi") continue;
    if (!boardEntrySupported(e.path)) {
      boardMarkUnsupported(e.label || e.path, e.path);
      continue;
    }
    const make = cards[e.path];
    if (make) box.appendChild(make());
  }
}
