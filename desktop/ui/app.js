import { icon, agentIcon } from "./icons.js";
import { applyBackground, backgroundFromSettings, initBackdrop } from "./backdrop.js";
import { areaChart, barChart, sparkline, ring, hexA } from "./charts.js";

const $ = (sel, root = document) => root.querySelector(sel);
const $$ = (sel, root = document) => Array.from(root.querySelectorAll(sel));

const state = {
  boot: null,
  route: "overview",
  range: "30d",
  from: "",
  to: "",
  filters: { agent: "", provider: "", model: "", project: "", session: "" },
  sessionSearch: "",
  sessionOffset: 0,
  agentFilter: "all",
  scanTimer: null,
  calendarMonth: "",
};

let nativeHidden = false;

window.addEventListener("error", (e) => console.error("ui error:", e.message, e.filename, e.lineno));
window.addEventListener("unhandledrejection", (e) => console.error("ui rejection:", e.reason));

/* ------------------------------------------------------------------ format */

const esc = (s) =>
  String(s ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

function compact(v) {
  const n = Number(v) || 0;
  const abs = Math.abs(n);
  if (abs >= 1e12) return `${trim(n / 1e12)}T`;
  if (abs >= 1e9) return `${trim(n / 1e9)}B`;
  if (abs >= 1e6) return `${trim(n / 1e6)}M`;
  if (abs >= 1e4) return `${trim(n / 1e3)}K`;
  return Math.round(n).toLocaleString("en-US");
}
function trim(v) {
  return v.toFixed(2).replace(/\.?0+$/, "");
}
function full(v) {
  return (Number(v) || 0).toLocaleString("en-US");
}
function money(v) {
  const n = Number(v) || 0;
  if (n <= 0) return "$0.00";
  if (n < 0.01) return `$${n.toFixed(4)}`;
  if (n < 100) return `$${n.toFixed(2)}`;
  if (n < 10000) return `$${n.toFixed(0)}`;
  return `$${compact(n)}`;
}
function pct(v) {
  return `${((Number(v) || 0) * 100).toFixed(1)}%`;
}
function ago(ts) {
  if (!ts) return "never";
  const diff = Date.now() - ts;
  if (diff < 0) return "just now";
  const m = Math.floor(diff / 60000);
  if (m < 1) return "just now";
  if (m < 60) return `${m}m ago`;
  const h = Math.floor(m / 60);
  if (h < 24) return `${h}h ago`;
  const d = Math.floor(h / 24);
  if (d < 30) return `${d}d ago`;
  return new Date(ts).toLocaleDateString("en-US", { month: "short", day: "numeric" });
}
function clock(ts) {
  if (!ts) return "—";
  return new Date(ts).toLocaleString("en-US", {
    month: "short",
    day: "numeric",
    hour: "numeric",
    minute: "2-digit",
  });
}
function duration(ms) {
  if (!ms || ms < 0) return "—";
  const s = Math.floor(ms / 1000);
  if (s < 60) return `${s}s`;
  const m = Math.floor(s / 60);
  if (m < 60) return `${m}m`;
  const h = Math.floor(m / 60);
  if (h < 48) return `${h}h ${m % 60}m`;
  return `${Math.floor(h / 24)}d ${h % 24}h`;
}
function dayLabel(iso) {
  const [, m, d] = iso.split("-");
  const months = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
  return `${months[Number(m) - 1]} ${Number(d)}`;
}
function hourLabel(h) {
  if (h === 0) return "12a";
  if (h === 12) return "12p";
  return h < 12 ? `${h}a` : `${h - 12}p`;
}
function deltaPill(current, previous) {
  if (!previous) return `<span class="delta">no prior data</span>`;
  const change = (current - previous) / previous;
  const cls = change > 0.0005 ? "up" : change < -0.0005 ? "down" : "";
  const arrow = change > 0.0005 ? "arrowUp" : change < -0.0005 ? "arrowDown" : "";
  return `<span class="delta ${cls}">${arrow ? icon(arrow, 11) : ""}${Math.abs(change * 100).toFixed(0)}%</span>`;
}

/* --------------------------------------------------------------------- api */

function rangeQuery(extra = {}) {
  const params = new URLSearchParams();
  params.set("range", state.range);
  if (state.range === "custom") {
    params.set("from", state.from);
    params.set("to", state.to);
  }
  for (const [k, v] of Object.entries(state.filters)) {
    if (v) params.set(k, v);
  }
  for (const [k, v] of Object.entries(extra)) {
    if (v !== "" && v != null) params.set(k, v);
  }
  return params.toString();
}

async function api(path, opts = {}) {
  const res = await fetch(path, { headers: { "Content-Type": "application/json" }, ...opts });
  const text = await res.text();
  let data = null;
  try {
    data = text ? JSON.parse(text) : null;
  } catch {
    data = { raw: text };
  }
  if (!res.ok) throw new Error(data?.error || `Request failed (${res.status})`);
  return data;
}

const post = (path, body) =>
  api(path, { method: "POST", body: body === undefined ? undefined : JSON.stringify(body) });

/* ------------------------------------------------------------------- shell */

const NAV = [
  {
    label: "Main",
    items: [
      { id: "overview", label: "Overview", icon: "overview" },
      { id: "widgets", label: "Widgets", icon: "widgets" },
      { id: "calendar", label: "Calendar", icon: "calendar" },
      { id: "analytics", label: "Analytics", icon: "analytics" },
      { id: "sessions", label: "Sessions", icon: "sessions" },
      { id: "models", label: "Models", icon: "models" },
      { id: "projects", label: "Projects", icon: "projects" },
    ],
  },
  {
    label: "AI tracking",
    items: [
      { id: "agents", label: "AI Agents", icon: "agents" },
      { id: "detection", label: "Detection Status", icon: "detection" },
    ],
  },
  {
    label: "Existing systems",
    items: [
      { id: "rank", label: "Rank", icon: "rank" },
      { id: "video", label: "Video Maker", icon: "video" },
    ],
  },
  {
    label: "App",
    items: [{ id: "settings", label: "Settings", icon: "settings" }],
  },
];

function renderNav() {
  const host = $("#nav");
  const activeAgents = state.boot?.counts?.agents ?? 0;
  host.innerHTML = NAV.map(
    (group) => `
    <div class="side-group">
      <div class="side-label">${group.label}</div>
      ${group.items
        .map(
          (item) => `
        <a class="side-item${state.route === item.id ? " active" : ""}" href="#/${item.id}"
           ${state.route === item.id ? 'aria-current="page"' : ""}>
          ${icon(item.icon, 16)}
          <span>${item.label}</span>
          ${item.id === "agents" && activeAgents ? `<span class="badge">${activeAgents}</span>` : ""}
        </a>`
        )
        .join("")}
    </div>`
  ).join("");

  const boot = state.boot;
  const scan = boot?.scan;
  const scanLine = $("#sideScan");
  if (scanLine) {
    scanLine.innerHTML = `
      <span>${scan?.scanning ? "Scanning agents…" : `Last scan ${ago(scan?.last_at)}`}</span>
      <b>${boot ? `${full(boot.rows)} usage rows` : "—"}</b>`;
  }
  updateStatusChip();
}

function updateSideScan() {
  const boot = state.boot;
  const scan = boot?.scan;
  const scanLine = $("#sideScan");
  if (!scanLine) return;
  scanLine.innerHTML = `
    <span>${scan?.scanning ? "Scanning agents…" : `Last scan ${ago(scan?.last_at)}`}</span>
    <b>${boot ? `${full(boot.rows)} usage rows` : "—"}</b>`;
}

function updateStatusChip() {
  const boot = state.boot;
  const chip = $("#tbStatus");
  if (!chip) return;
  const scanning = boot?.scan?.scanning;
  const error = boot?.scan?.error;
  chip.className = `tb-status${scanning ? " busy" : error ? " warn" : ""}`;
  chip.innerHTML = `<span class="dot"></span><span>${
    scanning ? "Scanning" : error ? "Needs attention" : `${state.boot?.counts?.agents ?? 0} agents tracking`
  }</span>`;
}

function toast(message, tone = "") {
  const host = $("#toasts");
  const node = document.createElement("div");
  node.className = "toast";
  if (tone) node.style.borderColor = "rgba(255,196,107,.4)";
  node.textContent = message;
  host.appendChild(node);
  setTimeout(() => node.remove(), 2600);
}

function setRange(range, extra = {}) {
  state.range = range;
  if (range !== "custom") {
    state.from = "";
    state.to = "";
  }
  Object.assign(state, extra);
  refresh();
}

function refresh() {
  const target = `#/${state.route}`;
  if (location.hash !== target) history.replaceState(null, "", target);
  render();
}

/* ------------------------------------------------------------------ router */

let routeMap = null;
function routes() {
  routeMap ??= {
    overview: pageOverview,
    widgets: pageWidgets,
    calendar: pageCalendar,
    analytics: pageAnalytics,
    sessions: pageSessions,
    models: pageModels,
    projects: pageProjects,
    agents: pageAgents,
    detection: pageDetection,
    rank: pageRank,
    video: pageVideo,
    settings: pageSettings,
  };
  return routeMap;
}

async function render() {
  // A slow page must never overwrite a newer one. Each render gets its own
  // container, so an earlier fetch that resolves late writes into a detached
  // node instead of replacing whatever the user is looking at.
  const previous = $("#main");
  const main = previous.cloneNode(false);
  main.classList.remove("arranging", "page-in");
  previous.replaceWith(main);

  const route = (location.hash.replace(/^#\/?/, "") || "overview").split("?")[0];
  state.route = routes()[route] ? route : "overview";
  renderNav();
  main.scrollTop = 0;
  const fn = routes()[state.route];
  try {
    await fn(main);
  } catch (error) {
    main.innerHTML = errorState(error.message || "Something went wrong", () => render());
  }
  // Every page arrives the same way: the shell fades and the blocks rise in a
  // short stagger. Cheap to run, and it makes tab switches feel intentional.
  main.classList.remove("page-in");
  const blocks = [...main.children];
  blocks.forEach((el, index) => {
    el.style.animationDelay = `${Math.min(index * 42, 240)}ms`;
  });
  requestAnimationFrame(() => main.classList.add("page-in"));
}

let softRefreshing = false;

// A background scan imported rows: redraw the current page in place, keeping
// the scroll position. Skipped while the user is typing, in a drawer, on a
// canvas page, or while the window is in the tray.
async function softRefresh() {
  if (softRefreshing || nativeHidden || document.hidden) return;
  if (["settings", "rank", "video", "widgets"].includes(state.route)) return;
  if (document.body.classList.contains("is-dragging") || $("#main")?.classList.contains("arranging"))
    return;
  if (document.querySelector(".drawer.on")) return;
  const active = document.activeElement;
  if (active && active.closest("input, select, textarea, [contenteditable='true']")) return;
  softRefreshing = true;
  try {
    const top = $("#main")?.scrollTop || 0;
    await render();
    const next = $("#main");
    if (next) next.scrollTop = top;
  } finally {
    softRefreshing = false;
  }
}

/** Move a page's blocks with the pointer. A press that does not travel is still
 *  an ordinary click; once it travels a few pixels the block lifts and follows
 *  the pointer, swapping places as it crosses each block's midpoint. The order
 *  is kept per page in localStorage. */
function makeSortable(container, key, selector, axis = "y") {
  if (!container) return;
  const items = [...container.children].filter((el) => el.matches && el.matches(selector));
  if (items.length < 2) return;

  const storeKey = `tokglass.order.${key}`;
  let drag = null;

  const persist = () => {
    const order = [...container.children]
      .filter((el) => items.includes(el))
      .map((el) => Number(el.dataset.sort));
    try {
      localStorage.setItem(storeKey, JSON.stringify(order));
    } catch {
      /* private mode, or storage full: the layout just is not remembered */
    }
  };

  items.forEach((el, index) => {
    el.dataset.sort = String(index);
    el.classList.add("sortable");
  });

  try {
    const saved = JSON.parse(localStorage.getItem(storeKey) || "null");
    if (Array.isArray(saved) && saved.length === items.length) {
      const byIndex = new Map(items.map((el, index) => [index, el]));
      for (const index of saved) {
        const el = byIndex.get(index);
        if (el) container.appendChild(el);
      }
    }
  } catch {
    /* ignore a stale layout */
  }

  // The block a press belongs to is the direct child of the container.
  const blockAt = (node) => {
    let el = node;
    while (el && el.parentElement !== container) el = el.parentElement;
    return el && el.matches?.(selector) ? el : null;
  };

  const onDown = (event) => {
    if (drag || event.button !== 0) return;
    // Rearranging is an explicit mode, so normal reading and text selection are
    // never hijacked by a stray drag.
    if (!container.closest(".arranging")) return;
    if (event.target.closest("a, button, input, select, textarea, label, [data-no-drag]")) return;
    const block = blockAt(event.target);
    if (!block) return;
    drag = { block, id: event.pointerId, x: event.clientX, y: event.clientY, moved: false };
    // A nested sortable (the stat row) handles its own drags; the page's blocks
    // must not also start moving.
    event.stopPropagation();
    // Listen only while a press is live, so repeated renders never pile up
    // window listeners that outlive their page.
    window.addEventListener("pointermove", onMove, { passive: true });
    window.addEventListener("pointerup", onUp);
    window.addEventListener("pointercancel", onUp);
  };

  const onMove = (event) => {
    if (!drag || event.pointerId !== drag.id) return;
    if (!drag.moved) {
      if (Math.hypot(event.clientX - drag.x, event.clientY - drag.y) < 5) return;
      drag.moved = true;
      drag.block.classList.add("dragging");
      document.body.classList.add("is-dragging");
      try {
        getSelection()?.removeAllRanges();
      } catch {}
      drag.block.setPointerCapture?.(event.pointerId);
    }
    const y = event.clientY;
    const x = event.clientX;
    const siblings = [...container.children].filter((el) => el !== drag.block && items.includes(el));
    const before = siblings.find((el) => {
      const box = el.getBoundingClientRect();
      return axis === "x" ? x < box.left + box.width / 2 : y < box.top + box.height / 2;
    });
    if (before) {
      if (drag.block.nextElementSibling !== before) container.insertBefore(drag.block, before);
      return;
    }
    const last = siblings[siblings.length - 1];
    if (last && drag.block.previousElementSibling !== last) container.appendChild(drag.block);
  };

  const onUp = (event) => {
    window.removeEventListener("pointermove", onMove);
    window.removeEventListener("pointerup", onUp);
    window.removeEventListener("pointercancel", onUp);
    if (!drag) return;
    if (drag.moved) {
      drag.block.classList.remove("dragging");
      document.body.classList.remove("is-dragging");
      try {
        drag.block.releasePointerCapture?.(event.pointerId);
      } catch {}
      persist();
      toast("Layout saved");
    }
    drag = null;
  };

  container.addEventListener("pointerdown", onDown);
}

function loadingState(main, cards = 4) {  main.innerHTML = `
    <div class="page-head"><div><div class="skeleton" style="width:170px;height:26px"></div>
      <div class="skeleton" style="width:230px;height:12px;margin-top:9px"></div></div></div>
    <div class="grid grid-4">${Array.from({ length: cards })
      .map(() => `<div class="surface card" style="height:118px"></div>`)
      .join("")}</div>
    <div class="grid grid-2 mt-10">
      <div class="surface card" style="height:260px"></div>
      <div class="surface card" style="height:260px"></div>
    </div>`;
}

function errorState(message, retry) {
  const node = document.createElement("div");
  node.className = "surface card";
  node.innerHTML = `
    <div class="empty">
      <div class="icon">${icon("warning", 19)}</div>
      <h3>That did not load</h3>
      <p>${esc(message)}</p>
      <button class="btn" id="retry">Try again</button>
    </div>`;
  node.querySelector("#retry").onclick = retry;
  return node;
}

function emptyState(title, body, actionLabel, onAction) {
  return `<div class="empty">
    <div class="icon">${icon("database", 19)}</div>
    <h3>${esc(title)}</h3>
    <p>${esc(body)}</p>
    ${actionLabel ? `<button class="btn primary" id="emptyAction">${esc(actionLabel)}</button>` : ""}
  </div>`;
}

/* ------------------------------------------------------------- shared bits */

function rangeSeg() {
  const options = [
    ["today", "Today"],
    ["7d", "7 days"],
    ["30d", "30 days"],
    ["month", "Month"],
    ["all", "All"],
  ];
  return `<div class="seg" role="group" aria-label="Date range">
    ${options
      .map(
        ([value, label]) =>
          `<button data-range="${value}" aria-pressed="${state.range === value}">${label}</button>`
      )
      .join("")}
    <button data-range="custom" aria-pressed="${state.range === "custom"}">Custom</button>
  </div>`;
}

function bindRange(root) {
  $$("[data-range]", root).forEach((btn) => {
    btn.onclick = () => {
      const value = btn.dataset.range;
      if (value === "custom") {
        openCustomRange();
        return;
      }
      setRange(value);
    };
  });
}

function openCustomRange() {
  if (state.range === "custom" && state.from && state.to) {
    refresh();
    return;
  }
  const today = new Date();
  const iso = (d) => d.toISOString().slice(0, 10);
  const from = new Date(today.getTime() - 13 * 86400000);
  const drawer = document.createElement("div");
  drawer.className = "drawer-scrim on";
  drawer.style.zIndex = "50";
  drawer.innerHTML = "";
  const panel = document.createElement("div");
  panel.className = "drawer on";
  panel.style.zIndex = "51";
  panel.innerHTML = `
    <div class="flex between center">
      <div class="page-title" style="font-size:18px">Custom range</div>
      <button class="btn ghost sm" id="closeRange" aria-label="Close">${icon("x", 14)}</button>
    </div>
    <label class="field"><span>From</span><input type="date" id="rangeFrom" value="${iso(from)}"></label>
    <label class="field"><span>To</span><input type="date" id="rangeTo" value="${iso(today)}"></label>
    <button class="btn primary" id="applyRange">Apply range</button>`;
  document.body.append(drawer, panel);
  const close = () => {
    drawer.remove();
    panel.remove();
  };
  drawer.onclick = close;
  panel.querySelector("#closeRange").onclick = close;
  panel.querySelector("#applyRange").onclick = () => {
    const f = panel.querySelector("#rangeFrom").value;
    const t = panel.querySelector("#rangeTo").value;
    if (!f || !t) {
      toast("Pick both dates");
      return;
    }
    close();
    state.range = "custom";
    state.from = f;
    state.to = t;
    refresh();
  };
}

function filterBar() {
  const facets = state.boot?.facets || { agents: [], providers: [], models: [], projects: [], sessions: [] };
  const select = (key, label, values, nameOf = (v) => v) => `
    <label class="field">
      <span>${label}</span>
      <select data-filter="${key}">
        <option value="">All</option>
        ${values
          .map(
            (v) =>
              `<option value="${esc(v)}" ${state.filters[key] === v ? "selected" : ""}>${esc(nameOf(v))}</option>`
          )
          .join("")}
      </select>
    </label>`;
  const agentName = (id) => state.boot?.agents?.find((a) => a.id === id)?.name || id;
  // Session ids are long hashes; two lines of the same session are not useful here.
  const sessionName = (id) => (id.length > 20 ? `${id.slice(0, 18)}…` : id);
  return `<div class="surface card">
    <div class="flex between center gap-14" style="flex-wrap:wrap">
      <div class="flex center gap-10" style="flex-wrap:wrap">
        ${rangeSeg()}
        ${state.range === "custom" ? `<span class="pill">${esc(state.from)} → ${esc(state.to)}</span>` : ""}
      </div>
      <div class="flex gap-10" style="flex-wrap:wrap">
        ${select("agent", "Agent", facets.agents, agentName)}
        ${select("provider", "Provider", facets.providers)}
        ${select("model", "Model", facets.models.slice(0, 60))}
        ${select("project", "Project", facets.projects.slice(0, 60))}
        ${select("session", "Session", (facets.sessions || []).slice(0, 80), sessionName)}
        <button class="btn ghost sm" id="clearFilters" style="align-self:flex-end">Reset</button>
      </div>
    </div>
  </div>`;
}

function bindFilterBar(root) {
  bindRange(root);
  $$("[data-filter]", root).forEach((select) => {
    select.onchange = () => {
      state.filters[select.dataset.filter] = select.value;
      state.sessionOffset = 0;
      refresh();
    };
  });
  const clear = $("#clearFilters", root);
  if (clear)
    clear.onclick = () => {
      state.filters = { agent: "", provider: "", model: "", project: "", session: "" };
      refresh();
    };
}

function statCard({
  label,
  value,
  suffix,
  iconName,
  delta,
  spark,
  foot,
  count,
  countFmt = "tokens",
  tint = "167,139,250",
}) {
  const animated = Number.isFinite(count) && count > 0;
  return `<div class="surface card stat" style="--tint:${tint}">
    <div class="stat-top">
      <span class="stat-icon">${icon(iconName, 14)}</span>
      <span class="stat-label">${label}</span>
    </div>
    <div class="stat-value"${
      animated ? ` data-count="${count}" data-fmt="${countFmt}"` : ""
    }>${value}${suffix ? `<small>${suffix}</small>` : ""}</div>
    <div class="stat-foot">
      <span class="stat-note">${foot || ""}</span>
      ${delta || ""}
    </div>
    ${spark ? `<canvas class="stat-spark" data-spark='${JSON.stringify(spark)}'></canvas>` : ""}
  </div>`;
}

function ringBox(id, size = 96) {
  return `<div class="chart-wrap" style="width:${size}px;height:${size}px;flex:none"><canvas id="${id}"></canvas></div>`;
}

function mountSparklines(root) {
  $$("[data-spark]", root).forEach((canvas) => {
    try {
      const values = JSON.parse(canvas.dataset.spark);
      sparkline(canvas, values);
    } catch {
      /* ignore */
    }
  });
}

function prefersReducedMotion() {
  return (
    document.body.classList.contains("reduce-motion") ||
    (window.matchMedia && matchMedia("(prefers-reduced-motion: reduce)").matches)
  );
}

/** Numbers count up once when a page arrives. It is the one piece of motion that
 *  carries meaning: you watch the value settle instead of appearing finished. */
function animateStats(root) {
  if (prefersReducedMotion()) return;
  $$("[data-count]", root).forEach((el) => {
    const target = Number(el.dataset.count);
    if (!Number.isFinite(target) || target <= 0) return;
    const format = el.dataset.fmt === "money" ? money : compact;
    const started = performance.now();
    const step = (now) => {
      const p = Math.min(1, (now - started) / 820);
      const eased = 1 - Math.pow(1 - p, 3);
      el.textContent = format(target * eased);
      if (p < 1) requestAnimationFrame(step);
      else el.textContent = format(target);
    };
    requestAnimationFrame(step);
  });
}

/** A soft tint follows the pointer across the stat cards. The gradient is CSS;
 *  this only sets two custom properties, one frame at a time. */
function mountCardGlow(root) {
  if (prefersReducedMotion()) return;
  let frame = 0;
  let last = null;
  root.addEventListener("pointermove", (event) => {
    const card = event.target.closest?.(".stat");
    if (!card || !root.contains(card)) return;
    last = { card, x: event.clientX, y: event.clientY };
    if (frame) return;
    frame = requestAnimationFrame(() => {
      frame = 0;
      if (!last) return;
      const box = last.card.getBoundingClientRect();
      last.card.style.setProperty("--mx", `${last.x - box.left}px`);
      last.card.style.setProperty("--my", `${last.y - box.top}px`);
    });
  });
  root.addEventListener("pointerleave", () => {
    $$(".stat", root).forEach((card) => {
      card.style.removeProperty("--mx");
      card.style.removeProperty("--my");
    });
  });
}

/** The Arrange switch: it only unlocks dragging, so text stays selectable while
 *  you read the dashboard. */
function bindArrange(main) {
  const btn = $("#arrangeBtn", main);
  if (!btn) return;
  const sync = () => {
    const on = main.classList.contains("arranging");
    btn.setAttribute("aria-pressed", String(on));
    btn.classList.toggle("primary", on);
    btn.classList.toggle("ghost", !on);
    btn.innerHTML = on ? `${icon("check", 14)} Done` : `${icon("move", 14)} Arrange`;
  };
  btn.onclick = () => {
    const on = !main.classList.contains("arranging");
    main.classList.toggle("arranging", on);
    sync();
    toast(on ? "Drag any block to move it, then press Done." : "Layout saved");
  };
  sync();
}

function chartTipHost(wrapper) {
  const tip = document.createElement("div");
  tip.className = "chart-tip";
  wrapper.appendChild(tip);
  return tip;
}

function shareBar(value, max) {
  const width = max > 0 ? Math.max(1, (value / max) * 100) : 0;
  return `<div class="bar-cell"><div class="bar-track"><div class="bar-fill" style="width:${width}%"></div></div></div>`;
}

/* ---------------------------------------------------------------- overview */

/* ----------------------------------------------------------------- calendar */

// The box is fully green at this many tokens in a day. The square root below
// makes the low end easy to reach: 25M is already a clear green step, while the
// top of the scale still has room to breathe.
const CAL_FULL_DAY = 1_000_000_000;

function calIntensity(tokens) {
  if (!tokens) return 0;
  return Math.min(1, Math.sqrt(tokens / CAL_FULL_DAY));
}

function localMonth() {
  const now = new Date();
  return `${now.getFullYear()}-${String(now.getMonth() + 1).padStart(2, "0")}`;
}

function shiftMonth(month, delta) {
  const [year, index] = month.split("-").map(Number);
  const date = new Date(year, index - 1 + delta, 1);
  return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}`;
}

function shortDate(iso) {
  if (!iso) return "—";
  return new Date(`${iso}T00:00:00`).toLocaleDateString("en-US", {
    month: "short",
    day: "numeric",
  });
}

function longDate(iso) {
  if (!iso) return "—";
  return new Date(`${iso}T00:00:00`).toLocaleDateString("en-US", {
    weekday: "short",
    month: "short",
    day: "numeric",
  });
}

async function pageCalendar(main) {
  loadingState(main, 4);
  const month = state.calendarMonth || localMonth();
  const data = await api(`/api/v1/calendar?month=${month}`);

  const [year, index] = data.month.split("-").map(Number);
  const firstDow = (new Date(year, index - 1, 1).getDay() + 6) % 7;
  const monthName = new Date(year, index - 1, 1).toLocaleDateString("en-US", { month: "long" });

  const cells = data.days
    .map((day, i) => {
      const tokens = Number(day.tokens) || 0;
      const heat = calIntensity(tokens);
      const future = day.date > data.today;
      const isToday = day.date === data.today;
      const classes = [
        "cal-cell",
        tokens ? "has" : "empty",
        heat >= 0.55 ? "hot" : "",
        future ? "future" : "",
        isToday ? "today" : "",
        tokens && day.date === data.peak.date ? "peak" : "",
      ]
        .filter(Boolean)
        .join(" ");
      const label = `${longDate(day.date)} · ${full(tokens)} tokens · ${money(day.cost)} · ${full(
        day.messages
      )} messages`;
      return `<div class="${classes}"${tokens ? ` style="--heat:${heat.toFixed(3)}"` : ""}
        title="${esc(label)}"${isToday ? ' aria-current="date"' : ""}>
        <span class="cal-num">${Number(day.date.slice(8))}</span>
        ${
          tokens
            ? `<span class="cal-tok">${compact(tokens)}</span>
               <span class="cal-cost">${money(day.cost)}</span>`
            : `<span class="cal-zero">${future ? "" : "0"}</span>`
        }
      </div>`;
    })
    .join("");

  // Weekly totals, Monday-first, clipped to the month. Only used for the
  // highlight strip under the grid.
  const weeks = [];
  data.days.forEach((day, i) => {
    const slot = Math.floor((firstDow + i) / 7);
    weeks[slot] ??= { tokens: 0, from: day.date, to: day.date };
    weeks[slot].tokens += Number(day.tokens) || 0;
    weeks[slot].to = day.date;
  });
  const busiest = weeks.reduce((best, week) => (week && week.tokens > (best?.tokens || 0) ? week : best), null);
  const totals = data.totals || {};
  const previous = data.previous || {};
  const canNext = data.month < localMonth();
  const hasSpend = (totals.tokens || 0) > 0;

  main.innerHTML = `
    ${pageHead(
      "Calendar",
      "One square per day. The more you spent, the greener it gets.",
      `<div class="cal-nav">
        <button class="btn sm ghost" id="calPrev" aria-label="Previous month">${icon("chevron", 14)}</button>
        <span class="cal-month" aria-live="polite">${esc(data.label)}</span>
        <button class="btn sm ghost" id="calNext" aria-label="Next month" ${canNext ? "" : "disabled"}>${icon(
        "chevron",
        14
      )}</button>
        <button class="btn sm" id="calToday" ${data.month === localMonth() ? "disabled" : ""}>Today</button>
      </div>`
    )}

    <div class="grid grid-4">
      ${statCard({
        label: "Tokens this month",
        value: compact(totals.tokens || 0),
        iconName: "activity",
        delta: deltaPill(totals.tokens || 0, previous.tokens || 0),
        foot: `${full(totals.messages || 0)} messages · vs last month`,
      })}
      ${statCard({
        label: "API-equivalent cost",
        value: money(totals.cost || 0),
        iconName: "cost",
        delta: deltaPill(totals.cost || 0, previous.cost || 0),
        foot: hasSpend
          ? `${money((totals.cost || 0) / Math.max(1, totals.active_days || 1))} per active day`
          : "No spend in this month",
      })}
      ${statCard({
        label: "Active days",
        value: `${totals.active_days || 0}<small>of ${data.days.length}</small>`,
        iconName: "calendar",
        foot: `${totals.green_days || 0} at ${compact(data.green_from)} or more`,
      })}
      ${statCard({
        label: "Best day",
        value: compact(data.peak.tokens || 0),
        iconName: "arrowUp",
        foot: data.peak.date ? longDate(data.peak.date) : "Nothing recorded yet",
      })}
    </div>

    <div class="surface card cal-card mt-10">
      <div class="cal-head">
        <div>
          <div class="cal-title">Daily spend</div>
          <div class="cal-sub">${esc(monthName)} ${year} · ${hasSpend ? `${compact(totals.tokens)} tokens across ${totals.active_days} active days` : "No token spend recorded this month"}</div>
        </div>
        <div class="cal-legend" aria-label="Colour scale">
          <span>Less</span>
          ${[0.06, 0.24, 0.44, 0.68, 0.96]
            .map(
              (step) =>
                `<span class="cal-swatch" style="--heat:${step}" aria-hidden="true"></span>`
            )
            .join("")}
          <span>More</span>
        </div>
      </div>

      <div class="cal-dow" aria-hidden="true">
        ${["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"]
          .map((d) => `<span>${d}</span>`)
          .join("")}
      </div>
      <div class="cal-grid" role="group" aria-label="${esc(data.label)} token spend">
        ${Array.from({ length: firstDow }, () => `<div class="cal-cell ghost" aria-hidden="true"></div>`).join("")}
        ${cells}
      </div>

      <div class="cal-foot">
        <div class="cal-foot-item">
          <span class="cal-foot-label">Best day</span>
          <span class="cal-foot-value">${data.peak.date ? `${shortDate(data.peak.date)} · ${compact(data.peak.tokens)}` : "—"}</span>
          <span class="cal-foot-note">${data.peak.date ? money(data.days.find((d) => d.date === data.peak.date)?.cost || 0) : ""}</span>
        </div>
        <div class="cal-foot-item">
          <span class="cal-foot-label">Busiest week</span>
          <span class="cal-foot-value">${busiest && busiest.tokens ? compact(busiest.tokens) : "—"}</span>
          <span class="cal-foot-note">${busiest && busiest.tokens ? `${shortDate(busiest.from)} – ${shortDate(busiest.to)}` : ""}</span>
        </div>
        <div class="cal-foot-item">
          <span class="cal-foot-label">Daily average</span>
          <span class="cal-foot-value">${compact(totals.avg_per_active || 0)}</span>
          <span class="cal-foot-note">on active days</span>
        </div>
        <div class="cal-foot-item">
          <span class="cal-foot-label">Green days</span>
          <span class="cal-foot-value">${totals.green_days || 0}</span>
          <span class="cal-foot-note">${compact(data.green_from)}+ tokens</span>
        </div>
      </div>
    </div>`;

  $("#calPrev", main).onclick = () => {
    state.calendarMonth = shiftMonth(data.month, -1);
    render();
  };
  $("#calNext", main).onclick = () => {
    if (!canNext) return;
    state.calendarMonth = shiftMonth(data.month, 1);
    render();
  };
  $("#calToday", main).onclick = () => {
    state.calendarMonth = "";
    render();
  };
}

/* ----------------------------------------------------------------- overview */

async function pageOverview(main) {
  loadingState(main);
  const [range, today, month] = await Promise.all([
    api(`/api/v1/overview?${rangeQuery()}`),
    api(`/api/v1/overview?range=today`),
    api(`/api/v1/overview?range=month`),
  ]);
  if (!state.boot?.rows) {
    main.innerHTML = pageHead("Overview", "Nothing tracked yet") + `<div class="surface card">${emptyState(
      "No usage found yet",
      "TokGlass looks for the logs your agents already write. Run a scan, or open AI Agents to see what it found.",
      "Scan now",
      () => startScan(true)
    )}</div>`;
    bindEmptyAction(main);
    return;
  }

  const totals = range.totals;
  const agents = (range.sources || []).slice(0, 5);
  const agentTotal = agents.reduce((s, a) => s + a.total, 0) || 1;
  const recent = range.recent || [];
  const sparkDays = (today.days || []).slice(-7).map((d) => d.total);

  main.innerHTML = `
    ${pageHead(
      "Overview",
      `${range.range.label} · ${compact(totals.total)} tokens · ${money(totals.cost)} · ${full(
        totals.messages
      )} messages`,
      `${rangeSeg()}<button class="btn ghost" id="arrangeBtn" aria-pressed="false">${icon(
        "move",
        14
      )} Arrange</button><button class="btn" id="scanNow">${icon("refresh", 14)} Scan now</button>`
    )}
    <div class="grid grid-4">
      ${statCard({
        label: "Tokens today",
        value: compact(today.totals.total),
        count: today.totals.total,
        countFmt: "tokens",
        tint: "167,139,250",
        iconName: "activity",
        delta: deltaPill(today.totals.total, today.prev.total),
        foot: `${full(today.totals.messages)} messages`,
        spark: sparkDays.length > 1 ? sparkDays : null,
      })}
      ${statCard({
        label: "Cost today",
        value: money(today.totals.cost),
        count: today.totals.cost,
        countFmt: "money",
        tint: "94,242,214",
        iconName: "cost",
        delta: deltaPill(today.totals.cost, today.prev.cost),
        foot: "API-equivalent",
      })}
      ${statCard({
        label: "Tokens this month",
        value: compact(month.totals.total),
        count: month.totals.total,
        countFmt: "tokens",
        tint: "91,140,255",
        iconName: "analytics",
        delta: deltaPill(month.totals.total, month.prev.total),
        foot: `${month.totals.active_days} active days`,
      })}
      ${statCard({
        label: "Cost this month",
        value: money(month.totals.cost),
        count: month.totals.cost,
        countFmt: "money",
        tint: "244,114,182",
        iconName: "cost",
        delta: deltaPill(month.totals.cost, month.prev.cost),
        foot: `${full(month.totals.sessions)} sessions`,
      })}
    </div>

    <div class="grid mt-10" style="grid-template-columns:minmax(0,1.62fr) minmax(0,1fr);gap:12px">
      <div class="surface card">
        <div class="card-head">
          <div class="card-title"><b>Usage over time</b></div>
          <div class="card-meta">${compact(totals.total)} tokens · ${full(totals.messages)} messages</div>
        </div>
        <div class="chart-wrap chart-h-220" id="trendWrap">
          <canvas id="trend"></canvas>
        </div>
      </div>
      <div class="col">
        <div class="surface card topmodel">
          <div class="card-head"><div class="card-title"><b>Top model</b></div><div class="card-meta">${
            range.top_model ? `${Math.round((range.top_model.total / Math.max(1, totals.total)) * 100)}% of range` : ""
          }</div></div>
          ${
            range.top_model
              ? `<div class="topmodel-name">${esc(range.top_model.key || "unattributed")}</div>
                 <div class="topmodel-track"><i style="width:${Math.max(
                   2,
                   Math.round((range.top_model.total / Math.max(1, totals.total)) * 100)
                 )}%"></i></div>
                 <div class="flex between center mt-10">
                   <span class="muted" style="font-size:12px">${compact(range.top_model.total)} tokens</span>
                   <span class="faint" style="font-size:12px">${money(range.top_model.cost)}</span>
                 </div>`
              : `<div class="muted" style="font-size:12.5px">No model information in this range.</div>`
          }
        </div>
        <div class="surface card grow">
          <div class="card-head"><div class="card-title"><b>Agents</b></div><div class="card-meta">${agents.length} active</div></div>
          <div class="flex gap-14 center">
            ${ringBox("agentRing")}
            <div class="grow stack" style="gap:7px">
              ${agents
                .map((a) => {
                  const meta = state.boot.agents.find((x) => x.id === a.id);
                  return `<div class="flex between center" style="font-size:12px">
                    <span class="truncate" style="max-width:130px">${esc(meta?.name || a.id)}</span>
                    <span class="faint tnum">${Math.round((a.total / agentTotal) * 100)}%</span>
                  </div>`;
                })
                .join("")}
            </div>
          </div>
        </div>
      </div>
    </div>

    <div class="surface card mt-10">
      <div class="card-head"><div class="card-title"><b>Recent activity</b></div><div class="card-meta">${recent.length} messages</div></div>
      ${
        recent.length
          ? `<div class="table-wrap"><table class="table"><thead><tr>
              <th>When</th><th>Agent</th><th>Model</th><th>Project</th>
              <th class="num">Tokens</th><th class="num">Cost</th>
            </tr></thead><tbody>
            ${recent
              .map((r) => {
                const meta = state.boot.agents.find((x) => x.id === r.source);
                return `<tr>
                  <td class="dim nowrap">${ago(r.ts)}</td>
                  <td class="nowrap">${esc(meta?.name || r.source)}</td>
                  <td class="truncate" style="max-width:230px">${esc(r.model || "—")}</td>
                  <td class="dim truncate" style="max-width:180px">${esc(r.project || "—")}</td>
                  <td class="num strong">${compact(r.total)}</td>
                  <td class="num dim">${money(r.cost)}</td>
                </tr>`;
              })
              .join("")}
            </tbody></table></div>`
          : `<div class="empty"><p>No messages in this range.</p></div>`
      }
    </div>`;

  bindRange(main);
  $("#scanNow")?.addEventListener("click", () => startScan(true));
  mountSparklines(main);
  animateStats(main);
  mountCardGlow(main);
  bindArrange(main);
  // Everything below the title is yours to rearrange; the order is remembered.
  makeSortable(main, "overview", ".grid:not(.grid-4), .surface");
  const statGrid = $(".grid.grid-4", main);
  if (statGrid) makeSortable(statGrid, "overview-stats", ".stat", "x");

  requestAnimationFrame(() => {
    const days = range.days || [];
    const trend = days.map((d) => ({ label: dayLabel(d.day), value: d.total, day: d.day, cost: d.cost }));
    const wrap = $("#trendWrap");
    const tip = wrap ? chartTipHost(wrap) : null;
    const canvas = $("#trend");
    if (canvas && trend.length) {
      areaChart(canvas, trend, {
        tip,
        labels: trend.map((p) => p.label),
        summary: `Daily tokens, ${trend[0].label} to ${trend[trend.length - 1].label}; ${compact(
          totals.total
        )} tokens in total.`,
        tipHtml: (p) =>
          `<b>${p.label}</b> · ${compact(p.value)} tokens · ${money(p.cost)}`,
      });
    }
    const ringCanvas = $("#agentRing");
    if (ringCanvas) {
      const palette = ["#a78bfa", "#5b8cff", "#5ef2d6", "#f472b6", "#facc15", "#94a3b8"];
      ring(
        ringCanvas,
        agents.map((a, i) => ({
          value: a.total,
          color: palette[i % palette.length],
          label: state.boot.agents.find((x) => x.id === a.id)?.name || a.id,
        }))
      );
    }

  });
}

function pageHead(title, sub, actions = "") {
  return `<div class="page-head">
    <div>
      <h1 class="page-title">${esc(title)}</h1>
      ${sub ? `<div class="page-sub">${sub}</div>` : ""}
    </div>
    ${actions ? `<div class="page-actions">${actions}</div>` : ""}
  </div>`;
}

function bindEmptyAction(root) {
  const btn = $("#emptyAction", root);
  if (btn) btn.onclick = () => startScan(true);
}

/* --------------------------------------------------------------- analytics */

async function pageAnalytics(main) {
  main.innerHTML = pageHead("Analytics", "Every statistic, filterable") ;
  const bar = document.createElement("div");
  bar.innerHTML = filterBar();
  main.appendChild(bar.firstElementChild);
  const body = document.createElement("div");
  body.className = "stack mt-10";
  body.innerHTML = `<div class="grid grid-2"><div class="surface card" style="height:220px"></div><div class="surface card" style="height:220px"></div></div>`;
  main.appendChild(body);
  bindFilterBar(main);

  const data = await api(`/api/v1/analytics?${rangeQuery()}`);
  const t = data.totals;
  const models = data.models || [];
  const providers = data.providers || [];
  const projects = data.projects || [];
  const sources = data.sources || [];
  const maxModel = models[0]?.total || 1;

  const mix = [
    { key: "input", label: "Input", value: t.input, color: "#a78bfa" },
    { key: "output", label: "Output", value: t.output, color: "#5b8cff" },
    { key: "cache_read", label: "Cache read", value: t.cache_read, color: "#5ef2d6" },
    { key: "cache_write", label: "Cache write", value: t.cache_write, color: "#f472b6" },
    { key: "reasoning", label: "Reasoning", value: t.reasoning, color: "#facc15" },
  ].filter((m) => m.value > 0);
  const mixTotal = mix.reduce((s, m) => s + m.value, 0) || 1;

  body.innerHTML = `
    <div class="grid grid-4">
      ${statCard({ label: "Total tokens", value: compact(t.total), iconName: "analytics", foot: data.range.label })}
      ${statCard({ label: "Messages", value: full(t.messages), iconName: "sessions", foot: `${full(t.sessions)} sessions` })}
      ${statCard({ label: "Avg per message", value: compact(data.averages.per_message), iconName: "activity", foot: `${compact(data.averages.per_day)} per day` })}
      ${statCard({ label: "Estimated cost", value: money(t.cost), iconName: "cost", foot: `${money(data.averages.cost_per_message)} per message` })}
    </div>

    <div class="grid grid-2">
      <div class="surface card">
        <div class="card-head"><div class="card-title"><b>Daily volume</b></div><div class="card-meta">peak ${compact(
          Math.max(...(data.days || []).map((d) => d.total), 0)
        )}</div></div>
        <div class="chart-wrap chart-h-160" id="dailyWrap"><canvas id="daily"></canvas></div>
      </div>
      <div class="surface card">
        <div class="card-head"><div class="card-title"><b>Time of day</b></div><div class="card-meta">busiest ${hourLabel(
          data.peak_hour
        )}</div></div>
        <div class="chart-wrap chart-h-160" id="hoursWrap"><canvas id="hours"></canvas></div>
      </div>
    </div>

    <div class="grid grid-2">
      <div class="surface card">
        <div class="card-head"><div class="card-title"><b>Token mix</b></div><div class="card-meta">cache hit ${pct(t.cache_hit)}</div></div>
        <div style="display:flex;height:10px;border-radius:99px;overflow:hidden;background:rgba(255,255,255,.05)">
          ${mix
            .map(
              (m) =>
                `<div style="width:${(m.value / mixTotal) * 100}%;background:${m.color};opacity:.85"></div>`
            )
            .join("")}
        </div>
        <div class="stack mt-10" style="gap:8px">
          ${mix
            .map(
              (m) => `<div class="flex between center" style="font-size:12px">
                <span class="flex center gap-6"><i style="width:8px;height:8px;border-radius:3px;background:${m.color};display:inline-block"></i>${m.label}</span>
                <span class="faint tnum">${compact(m.value)} · ${Math.round((m.value / mixTotal) * 100)}%</span>
              </div>`
            )
            .join("")}
        </div>
      </div>
      <div class="surface card">
        <div class="card-head"><div class="card-title"><b>Throughput</b></div><div class="card-meta">${t.active_days} active days</div></div>
        <div class="stack" style="gap:9px;font-size:12.5px">
          ${[
            ["Per minute", compact(data.averages.per_minute)],
            ["Per hour", compact(data.averages.per_hour)],
            ["Per active day", compact(data.averages.per_day)],
            ["Cost per day", money(data.averages.cost_per_day)],
            ["Peak day", `${data.peak_day.day ? dayLabel(data.peak_day.day) : "—"} · ${full(data.peak_day.count)} msgs`],
            ["Longest context", compact(data.max_context || 0)],
          ]
            .map(
              ([k, v]) =>
                `<div class="flex between"><span class="muted">${k}</span><span class="tnum">${v}</span></div>`
            )
            .join("")}
        </div>
      </div>
    </div>

    <div class="surface card">
      <div class="card-head"><div class="card-title"><b>Models</b></div><div class="card-meta">${models.length} in range</div></div>
      ${
        models.length
          ? `<table class="table"><thead><tr>
              <th>Model</th><th style="width:22%">Share</th><th class="num">Tokens</th>
              <th class="num">In / Out</th><th class="num">Messages</th><th class="num">Cost</th>
            </tr></thead><tbody>
            ${models
              .slice(0, 12)
              .map(
                (m) => `<tr>
                  <td class="truncate" style="max-width:260px">${esc(m.key || "unattributed")}</td>
                  <td>${shareBar(m.total, maxModel)}</td>
                  <td class="num strong">${compact(m.total)}</td>
                  <td class="num dim">${compact(m.input)} / ${compact(m.output)}</td>
                  <td class="num dim">${full(m.messages)}</td>
                  <td class="num dim">${money(m.cost)}</td>
                </tr>`
              )
              .join("")}
            </tbody></table>`
          : `<div class="empty"><p>No model data in this range.</p></div>`
      }
    </div>

    <div class="grid grid-2">
      <div class="surface card">
        <div class="card-head"><div class="card-title"><b>Agents</b></div></div>
        ${
          sources.length
            ? `<table class="table"><tbody>${sources
                .map((s) => {
                  const meta = state.boot.agents.find((a) => a.id === s.key);
                  return `<tr>
                    <td class="truncate" style="max-width:150px">${esc(meta?.name || s.key)}</td>
                    <td>${shareBar(s.total, sources[0].total)}</td>
                    <td class="num strong">${compact(s.total)}</td>
                    <td class="num dim">${money(s.cost)}</td>
                  </tr>`;
                })
                .join("")}</tbody></table>`
            : `<div class="empty"><p>No agent data.</p></div>`
        }
      </div>
      <div class="surface card">
        <div class="card-head"><div class="card-title"><b>Projects</b></div></div>
        ${
          projects.length
            ? `<table class="table"><tbody>${projects
                .slice(0, 10)
                .map(
                  (p) => `<tr>
                    <td class="truncate" style="max-width:150px">${esc(p.key || "unknown")}</td>
                    <td>${shareBar(p.total, projects[0].total)}</td>
                    <td class="num strong">${compact(p.total)}</td>
                    <td class="num dim">${money(p.cost)}</td>
                  </tr>`
                )
                .join("")}</tbody></table>`
            : `<div class="empty"><p>No project attribution.</p></div>`
        }
      </div>
    </div>`;

  requestAnimationFrame(() => {
    const days = data.days || [];
    if ($("#daily")) {
      const wrap = $("#dailyWrap");
      const tip = wrap ? chartTipHost(wrap) : null;
      const points = days.map((d) => ({ label: dayLabel(d.day), value: d.total, day: d.day, cost: d.cost }));
      barChart($("#daily"), points, {
        tip,
        labels: days.map((d) => dayLabel(d.day)),
        summary: `Daily tokens across ${days.length} days, peak ${compact(
          Math.max(...days.map((d) => d.total), 0)
        )} tokens.`,
        tipHtml: (p) => `<b>${p.label}</b> · ${compact(p.value)} tokens · ${money(p.cost)}`,
      });
    }
    if ($("#hours")) {
      const wrap = $("#hoursWrap");
      const tip = wrap ? chartTipHost(wrap) : null;
      const points = (data.hours || []).map((v, h) => ({
        label: `${hourLabel(h)} – ${hourLabel((h + 1) % 24)}`,
        value: v,
      }));
      barChart($("#hours"), points, {
        tip,
        labels: points.map((_, h) => (h % 3 === 0 ? hourLabel(h) : "")),
        summary: `Tokens per hour of the day, busiest at ${hourLabel(data.peak_hour)}.`,
        tipHtml: (p) => `<b>${p.label}</b> · ${compact(p.value)} tokens`,
      });
    }

  });
}

/* ---------------------------------------------------------------- sessions */

async function pageSessions(main) {
  main.innerHTML = pageHead("Sessions", "One row per conversation, no prompt content");
  const bar = document.createElement("div");
  bar.innerHTML = filterBar();
  main.appendChild(bar.firstElementChild);
  const list = document.createElement("div");
  list.className = "mt-10";
  main.appendChild(list);
  bindFilterBar(main);

  const limit = 40;
  const data = await api(
    `/api/v1/sessions?${rangeQuery({ search: state.sessionSearch, limit, offset: state.sessionOffset })}`
  );
  const rows = data.rows || [];

  list.innerHTML = `<div class="surface card">
    <div class="card-head">
      <div class="card-title"><b>Sessions</b></div>
      <div class="flex gap-10 center">
        <div class="field" style="width:240px">
          <input type="text" id="sessionSearch" placeholder="Search session, project, model" value="${esc(
            state.sessionSearch
          )}" aria-label="Search sessions">
        </div>
        <span class="card-meta">${full(data.total)} total</span>
      </div>
    </div>
    ${
      rows.length
        ? `<table class="table"><thead><tr>
            <th>Last activity</th><th>Agent</th><th>Model</th><th>Project</th>
            <th class="num">Duration</th><th class="num">Messages</th>
            <th class="num">Tokens</th><th class="num">Cost</th><th></th>
          </tr></thead><tbody>
          ${rows
            .map((s) => {
              const meta = state.boot.agents.find((a) => a.id === s.source);
              return `<tr class="clickable" tabindex="0" data-session="${esc(s.id)}">
                <td class="dim nowrap">${ago(s.last)}</td>
                <td class="nowrap">${esc(meta?.name || s.source)}</td>
                <td class="truncate" style="max-width:200px">${esc(s.model || "—")}</td>
                <td class="dim truncate" style="max-width:150px">${esc(s.project || "—")}</td>
                <td class="num dim">${duration(s.duration_ms)}</td>
                <td class="num dim">${full(s.messages)}</td>
                <td class="num strong">${compact(s.total)}</td>
                <td class="num dim">${money(s.cost)}</td>
                <td class="dim">${icon("chevron", 13)}</td>
              </tr>`;
            })
            .join("")}
          </tbody></table>
          <div class="flex between center mt-10">
            <span class="faint" style="font-size:11.5px">Showing ${data.offset + 1}–${Math.min(
              data.offset + limit,
              data.total
            )} of ${full(data.total)}</span>
            <div class="flex gap-6">
              <button class="btn sm" id="prevPage" ${data.offset === 0 ? "disabled" : ""}>Previous</button>
              <button class="btn sm" id="nextPage" ${
                data.offset + limit >= data.total ? "disabled" : ""
              }>Next</button>
            </div>
          </div>`
        : `<div class="empty"><div class="icon">${icon("sessions", 19)}</div>
            <h3>No sessions here</h3><p>Try a wider range, or clear the filters.</p></div>`
    }
  </div>`;

  const input = $("#sessionSearch", main);
  let timer = null;
  input.oninput = () => {
    clearTimeout(timer);
    timer = setTimeout(() => {
      state.sessionSearch = input.value;
      state.sessionOffset = 0;
      refresh();
      requestAnimationFrame(() => {
        const next = $("#sessionSearch");
        if (next) {
          next.focus();
          next.setSelectionRange(next.value.length, next.value.length);
        }
      });
    }, 260);
  };
  $("#prevPage", main)?.addEventListener("click", () => {
    state.sessionOffset = Math.max(0, state.sessionOffset - limit);
    refresh();
  });
  $("#nextPage", main)?.addEventListener("click", () => {
    state.sessionOffset += limit;
    refresh();
  });
  $$("[data-session]", main).forEach((row) => {
    const open = () => openSession(row.dataset.session);
    row.onclick = open;
    row.onkeydown = (e) => {
      if (e.key === "Enter" || e.key === " ") {
        e.preventDefault();
        open();
      }
    };
  });
}

async function openSession(id) {
  const scrim = document.createElement("div");
  scrim.className = "drawer-scrim";
  const panel = document.createElement("aside");
  panel.className = "drawer";
  panel.setAttribute("role", "dialog");
  panel.setAttribute("aria-label", "Session detail");
  panel.innerHTML = `<div class="skeleton" style="height:80px"></div>`;
  document.body.append(scrim, panel);
  requestAnimationFrame(() => {
    scrim.classList.add("on");
    panel.classList.add("on");
  });

  const close = () => {
    scrim.classList.remove("on");
    panel.classList.remove("on");
    setTimeout(() => {
      scrim.remove();
      panel.remove();
    }, 200);
    document.removeEventListener("keydown", onKey);
  };
  const onKey = (e) => {
    if (e.key === "Escape") close();
  };
  document.addEventListener("keydown", onKey);
  scrim.onclick = close;

  try {
    const detail = await api(`/api/v1/session?id=${encodeURIComponent(id)}`);
    const t = detail.totals;
    panel.innerHTML = `
      <div class="flex between center">
        <div>
          <div class="page-title" style="font-size:17px">Session</div>
          <div class="mono faint" style="margin-top:4px">${esc(id)}</div>
        </div>
        <button class="btn ghost sm" id="closeDrawer" aria-label="Close">${icon("x", 14)}</button>
      </div>
      <div class="grid grid-2" style="gap:8px">
        ${[
          ["Total tokens", compact(t.total)],
          ["Cost", money(t.cost)],
          ["Messages", full(t.messages)],
          ["Cache hit", pct(t.cache_hit)],
          ["Input", compact(t.input)],
          ["Output", compact(t.output)],
          ["Cache read", compact(t.cache_read)],
          ["Cache write", compact(t.cache_write)],
        ]
          .map(
            ([k, v]) => `<div class="surface card" style="padding:10px 12px">
              <div class="stat-label">${k}</div>
              <div class="tnum" style="font-size:17px;font-weight:600;margin-top:2px">${v}</div>
            </div>`
          )
          .join("")}
      </div>
      <div class="surface card" style="padding:14px">
        <div class="card-title mb-10"><b>By day</b></div>
        <table class="table"><tbody>
          ${(detail.days || [])
            .map(
              (d) => `<tr><td>${dayLabel(d.day)}</td>
                <td class="num">${full(d.messages)} msgs</td>
                <td class="num strong">${compact(d.total)}</td>
                <td class="num dim">${money(d.cost)}</td></tr>`
            )
            .join("")}
        </tbody></table>
      </div>
      <div class="surface card" style="padding:14px">
        <div class="card-title mb-10"><b>By model</b></div>
        <table class="table"><tbody>
          ${(detail.models || [])
            .map(
              (m) => `<tr><td class="truncate" style="max-width:200px">${esc(m.key)}</td>
                <td class="num">${full(m.messages)} msgs</td>
                <td class="num strong">${compact(m.total)}</td>
                <td class="num dim">${money(m.cost)}</td></tr>`
            )
            .join("")}
        </tbody></table>
      </div>
      <p class="faint" style="font-size:11.5px;line-height:1.5">
        Tokens and timings only. TokGlass never stores or shows prompts, responses or code.
      </p>`;
    panel.querySelector("#closeDrawer").onclick = close;

  } catch (error) {
    panel.innerHTML = `<div class="empty"><p>${esc(error.message)}</p></div>`;
  }
}

/* ------------------------------------------------------------ models/projects */

async function groupedPage(main, title, sub, endpoint, keyLabel, extras) {
  main.innerHTML = pageHead(title, sub);
  const bar = document.createElement("div");
  bar.innerHTML = filterBar();
  main.appendChild(bar.firstElementChild);
  bindFilterBar(main);

  const data = await api(`${endpoint}?${rangeQuery()}`);
  const rows = data.rows || [];
  const top = rows[0]?.total || 1;
  const body = document.createElement("div");
  body.className = "mt-10";
  body.innerHTML = `<div class="surface card">
    <div class="card-head"><div class="card-title"><b>${esc(keyLabel)}</b></div>
      <div class="card-meta">${rows.length} entries · ${compact(data.totals.total)} tokens</div></div>
    ${
      rows.length
        ? `<table class="table"><thead><tr>
            <th>${esc(keyLabel)}</th><th style="width:26%">Share</th>
            <th class="num">Tokens</th><th class="num">Input</th><th class="num">Output</th>
            <th class="num">Cache</th><th class="num">Messages</th><th class="num">Sessions</th><th class="num">Cost</th>
          </tr></thead><tbody>
          ${rows
            .map(
              (r) => `<tr>
                <td class="truncate" style="max-width:280px">${esc(r.key || "unattributed")}</td>
                <td>${shareBar(r.total, top)}</td>
                <td class="num strong">${compact(r.total)}</td>
                <td class="num dim">${compact(r.input)}</td>
                <td class="num dim">${compact(r.output)}</td>
                <td class="num dim">${compact(r.cache_read + r.cache_write)}</td>
                <td class="num dim">${full(r.messages)}</td>
                <td class="num dim">${full(r.sessions)}</td>
                <td class="num dim">${money(r.cost)}</td>
              </tr>`
            )
            .join("")}
          </tbody></table>`
        : `<div class="empty"><h3>Nothing in this range</h3><p>Widen the dates or clear the filters.</p></div>`
    }
  </div>`;
  main.appendChild(body);

  void extras;
}

const pageModels = (main) =>
  groupedPage(main, "Models", "Which model is doing the work", "/api/v1/models", "Model");
const pageProjects = (main) =>
  groupedPage(main, "Projects", "Where the tokens were spent", "/api/v1/projects", "Project");

/* --------------------------------------------------------------- agents view */

const STATUS_LABEL = {
  tracking: "Tracking",
  detected: "Detected",
  empty: "No usage yet",
  attention: "Needs attention",
  paused: "Paused",
  "not-installed": "Not installed",
  unsupported: "Unsupported source",
};

function statusPill(status) {
  const cls = status === "not-installed" ? "not-installed" : status === "empty" ? "no-usage" : status;
  return `<span class="pill ${cls}"><span class="dot"></span>${STATUS_LABEL[status] || status}</span>`;
}

async function pageAgents(main) {
  main.innerHTML = pageHead("AI Agents", "Automatic detection, one adapter per agent");
  const data = await api("/api/v1/agents");
  const agents = data.agents || [];
  const counts = {
    tracking: agents.filter((a) => a.status === "tracking").length,
    detected: agents.filter((a) => a.status === "detected" || a.status === "empty").length,
    attention: agents.filter((a) => a.status === "attention").length,
    off: agents.filter((a) => a.status === "paused").length,
  };

  const filter = state.agentFilter;
  const visible = agents.filter((a) => {
    if (filter === "all") return true;
    if (filter === "tracking") return a.status === "tracking";
    if (filter === "detected") return a.status === "detected" || a.status === "empty";
    if (filter === "attention") return a.status === "attention";
    if (filter === "off") return a.status === "paused";
    return true;
  });

  main.innerHTML += `
    <div class="grid grid-4">
      ${statCard({ label: "Tracking", value: String(counts.tracking), iconName: "agents", foot: "writing usage" })}
      ${statCard({ label: "Detected, no usage", value: String(counts.detected), iconName: "detection", foot: "installed" })}
      ${statCard({ label: "Needs attention", value: String(counts.attention), iconName: "warning", foot: "see error" })}
      ${statCard({ label: "Paused", value: String(counts.off), iconName: "clock", foot: "not scanned" })}
    </div>

    <div class="flex between center mt-10" style="flex-wrap:wrap;gap:10px">
      <div class="flex gap-6" style="flex-wrap:wrap" role="group" aria-label="Filter agents">
        ${[
          ["all", "All"],
          ["tracking", "Tracking"],
          ["detected", "Detected"],
          ["attention", "Attention"],
          ["off", "Paused"],
        ]
          .map(
            ([id, label]) =>
              `<button class="btn sm" data-agent-filter="${id}" aria-pressed="${
                state.agentFilter === id
              }">${label}</button>`
          )
          .join("")}
      </div>
      <div class="flex gap-6">
        <button class="btn" id="rescanAll">${icon("refresh", 14)} Rescan everything</button>
      </div>
    </div>

    <div class="agent-grid mt-10">
      ${visible
        .map(
          (a) => `<div class="surface card agent">
            <div class="agent-top">
              <div class="glyph" style="color:${esc(a.accent)}">${agentIcon(a.glyph, 17)}</div>
              <div class="grow">
                <div class="agent-name">${esc(a.name)}</div>
                <div class="agent-vendor">${esc(a.vendor)} · ${esc(a.method)}</div>
              </div>
              ${statusPill(a.status)}
            </div>
            <div class="agent-nums">
              <div class="agent-num"><b>${compact(a.tokens)}</b><span>tokens</span></div>
              <div class="agent-num"><b>${money(a.cost)}</b><span>cost</span></div>
              <div class="agent-num"><b>${full(a.messages)}</b><span>messages</span></div>
            </div>
            <div class="agent-note">
              ${
                a.error
                  ? `<span style="color:var(--warn)">${esc(a.error)}</span>`
                  : a.supported
                  ? `Last sync ${ago(a.last_scan)}${a.last_rows ? ` · ${full(a.last_rows)} rows imported` : ""}`
                  : esc(a.note)
              }
            </div>
            ${
              a.supported
                ? `<div class="agent-actions">
                    <button class="btn sm" data-rescan="${esc(a.id)}">${icon("refresh", 12)} Rescan</button>
                    <button class="btn sm ghost" data-toggle="${esc(a.id)}" data-enabled="${
                    a.enabled ? "1" : "0"
                  }">${a.enabled ? "Pause" : "Resume"}</button>
                    ${
                      a.location
                        ? `<button class="btn sm ghost" data-open="${esc(a.id)}" title="${esc(
                            a.location
                          )}">${icon("folder", 12)} Location</button>`
                        : ""
                    }
                  </div>`
                : `<div class="agent-actions"><span class="pill">${icon("shield", 11)} No local usage log</span></div>`
            }
          </div>`
        )
        .join("")}
    </div>`;

  $$("[data-agent-filter]", main).forEach((btn) => {
    btn.onclick = () => {
      state.agentFilter = btn.dataset.agentFilter;
      render();
    };
  });
  $("#rescanAll", main).onclick = async (e) => {
    e.currentTarget.disabled = true;
    await post("/api/v1/agents/rescan");
    toast("Rescan started");
    watchScan(() => render());
  };
  $$("[data-rescan]", main).forEach((btn) => {
    btn.onclick = async () => {
      btn.disabled = true;
      await post(`/api/v1/agents/rescan?id=${encodeURIComponent(btn.dataset.rescan)}`);
      toast("Rescan started");
      watchScan(() => render());
    };
  });
  $$("[data-toggle]", main).forEach((btn) => {
    btn.onclick = async () => {
      const enabled = btn.dataset.enabled === "1";
      await post(`/api/v1/agents/enable?id=${encodeURIComponent(btn.dataset.toggle)}&enabled=${enabled ? 0 : 1}`);
      toast(enabled ? "Tracking paused" : "Tracking resumed");
      render();
    };
  });
  $$("[data-open]", main).forEach((btn) => {
    btn.onclick = () => {
      const agent = agents.find((a) => a.id === btn.dataset.open);
      navigator.clipboard?.writeText(agent?.location || "").catch(() => {});
      toast(agent?.location ? "Data location copied" : "No location");
    };
  });

}

function watchScan(then) {
  clearInterval(state.scanTimer);
  state.scanTimer = setInterval(async () => {
    try {
      const status = await api("/api/v1/status");
      if (!status.scanning) {
        clearInterval(state.scanTimer);
        state.boot.scan = {
          ...state.boot.scan,
          scanning: false,
          last_ms: status.last_ms,
          last_at: status.last_at,
          error: status.error,
        };
        state.boot.rows = status.rows;
        updateStatusChip();
        then?.();
      }
    } catch {
      clearInterval(state.scanTimer);
    }
  }, 1200);
}

async function startScan(force) {
  await post(`/api/v1/scan?force=${force ? 1 : 0}`);
  if (state.boot) state.boot.scan.scanning = true;
  updateStatusChip();
  toast("Scanning agent logs…");
  watchScan(async () => {
    state.boot = await api("/api/v1/bootstrap");
    render();
  });
}

/* ------------------------------------------------------------ detection view */

async function pageDetection(main) {
  main.innerHTML = pageHead("Detection Status", "What is installed, and what TokGlass can read");
  const data = await api("/api/v1/detection");
  const rows = data.agents || [];

  main.innerHTML += `
    <div class="surface card">
      <div class="card-head">
        <div class="card-title"><b>Sources</b></div>
        <div class="card-meta">${rows.filter((r) => r.detected).length} detected on this machine</div>
      </div>
      <div class="table-wrap" tabindex="0" role="region" aria-label="Detected sources">
      <table class="table">
        <thead><tr><th>Agent</th><th>Status</th><th>Method</th><th>Data location</th><th class="num">Files</th><th class="num">Size</th><th></th></tr></thead>
        <tbody>
        ${rows
          .map((a) => {
            const root = (a.roots || []).find((r) => r.exists) || (a.roots || [])[0];
            return `<tr>
              <td class="nowrap"><div class="flex center gap-6">
                <span style="color:${esc(a.accent)};display:inline-flex">${agentIcon(a.glyph, 14)}</span>
                <span>${esc(a.name)}</span></div></td>
              <td>${
                !a.supported
                  ? `<span class="pill unsupported"><span class="dot"></span>No usage source</span>`
                  : a.detected
                  ? `<span class="pill tracking"><span class="dot"></span>Detected</span>`
                  : `<span class="pill not-installed"><span class="dot"></span>Not installed</span>`
              }</td>
              <td class="dim nowrap">${esc(a.method)}</td>
              <td class="mono dim truncate" style="max-width:420px" title="${esc(root?.path || "")}">
                ${esc(root?.path || "—")}
              </td>
              <td class="num dim">${root?.exists ? full(root.files) : "—"}</td>
              <td class="num dim">${root?.exists ? `${(root.bytes / 1048576).toFixed(1)} MB` : "—"}</td>
              <td>${
                root?.exists
                  ? `<button class="btn sm ghost" data-copy="${esc(root.path)}">${icon("external", 12)} Copy path</button>`
                  : ""
              }</td>
            </tr>`;
          })
          .join("")}
        </tbody>
      </table>
      </div>
    </div>

    <div class="surface card mt-10">
      <div class="card-head"><div class="card-title"><b>How tracking works</b></div></div>
      <div class="stack" style="gap:10px;font-size:12.5px;line-height:1.55;color:var(--muted)">
        <p>TokGlass reads the usage files your agents already write, on this machine only. Nothing is uploaded
        and no account is needed. Only token counts, model names, timestamps, session ids and project folder
        names are stored — never prompts, responses, code or credentials.</p>
        <p>Files are read incrementally: transcript files resume from the last complete line, and OpenCode's
        database is opened read-only with a time cursor. Launch hooks are not installed for any agent, so
        there is nothing to uninstall.</p>
        <p>Where a product keeps usage on its own servers (ChatGPT, the Claude apps), the row above says so
        instead of reporting a guessed number.</p>
      </div>
    </div>`;

  $$("[data-copy]", main).forEach((btn) => {
    btn.onclick = () => {
      navigator.clipboard?.writeText(btn.dataset.copy).catch(() => {});
      toast("Path copied");
    };
  });

}

/* ------------------------------------------------------------ rank / video */

function legacyPage(main, which) {
  const isRank = which === "rank";
  const note = isRank
    ? "Rank card with a worldwide percentile, plus a rank-up video that starts on the tier below yours. PNG, GIF and MP4, with square corners for WhatsApp."
    : "The video maker: date range, background, PNG, GIF and MP4, with square corners for WhatsApp.";
  main.innerHTML = `
    <div class="frame-page">
      <div class="frame-note">
        <span>${note}</span>
        <span class="flex gap-6">
          <button class="btn sm ghost" id="frameReload">${icon("refresh", 12)} Reload</button>
          <a class="btn sm ghost" href="/legacy/card" target="_blank" rel="noreferrer">
            ${icon("external", 12)} Open alone
          </a>
        </span>
      </div>
      <iframe class="legacy-frame" id="legacyFrame" src="/legacy/card" title="${
        isRank ? "Rank card" : "Video maker"
      }"></iframe>
    </div>`;

  const frame = $("#legacyFrame", main);
  frame.addEventListener("load", () => {
    try {
      const doc = frame.contentDocument;
      const target = doc.getElementById(isRank ? "tab-rank" : "tab-usage");
      if (target) target.click();
    } catch {
      /* same origin, but never break the page if it is not ready */
    }
  });
  $("#frameReload", main).onclick = () => {
    frame.src = `/legacy/card?t=${Date.now()}`;
  };
}

const pageRank = (main) => legacyPage(main, "rank");
const pageVideo = (main) => legacyPage(main, "video");

/* ----------------------------------------------------------------- widgets */

const WIDGET_TIERS = [
  { name: "Wanderer", min: 0, pct: 60, accent: "#c9ced9" },
  { name: "Shade", min: 25e6, pct: 25, accent: "#8ff0de" },
  { name: "Wraith", min: 150e6, pct: 10, accent: "#9cc8ff" },
  { name: "Phantom", min: 600e6, pct: 1, accent: "#d2b8ff" },
  { name: "Sovereign", min: 2.5e9, pct: 0.5, accent: "#ffb0b8" },
];

const WIDGET_COPY = {
  today: { name: "Today", note: "Tokens and spend so far today." },
  month: { name: "This month", note: "Month to date, with active days." },
  rank: { name: "Rank", note: "Your tier and worldwide percentile." },
  trend: { name: "14-day trend", note: "A sparkline of the last two weeks." },
  models: { name: "Top models", note: "Where this month's tokens went." },
  calendar: { name: "Month grid", note: "One square per day, greener with spend." },
};

/** A small, honest rendering of what each floating card shows. It uses the same
 *  numbers the real widget windows fetch, so the page is a preview, not a mock. */
function widgetPreview(id, data) {
  if (!data) return `<div class="wprev-empty">Waiting for data…</div>`;
  const today = data.today || {};
  const month = data.month || {};

  if (id === "today") {
    const before = Number(data.yesterday?.tokens) || 0;
    const now = Number(today.tokens) || 0;
    const change = before > 0 ? Math.round(((now - before) / before) * 100) : null;
    return `<div class="wprev">
      <div class="wprev-big">${compact(now)}<span>tokens</span></div>
      <div class="wprev-row">
        <span>${money(today.cost)}</span><i></i><span>${full(today.messages)} msgs</span>
        ${
          change === null
            ? ""
            : `<em class="${change < 0 ? "down" : ""}">${change >= 0 ? "+" : ""}${change}%</em>`
        }
      </div>
    </div>`;
  }

  if (id === "month") {
    return `<div class="wprev">
      <div class="wprev-big">${compact(month.tokens)}<span>tokens</span></div>
      <div class="wprev-row">
        <span>${money(month.cost)}</span><i></i><span>${full(month.active_days)} of ${full(
      month.days
    )} days active</span>
      </div>
      <div class="wprev-track"><i style="width:${Math.min(
        100,
        Math.round(((Number(month.active_days) || 0) / Math.max(1, Number(month.days) || 1)) * 100)
      )}%"></i></div>
    </div>`;
  }

  if (id === "rank") {
    const week = Number(data.week?.tokens) || 0;
    let index = 0;
    WIDGET_TIERS.forEach((tier, i) => {
      if (week >= tier.min) index = i;
    });
    const tier = WIDGET_TIERS[index];
    const next = WIDGET_TIERS[index + 1];
    const progress = next ? Math.min(1, (week - tier.min) / (next.min - tier.min)) : 1;
    return `<div class="wprev">
      <div class="wprev-rank" style="color:${tier.accent}">${tier.name}</div>
      <div class="wprev-pill">Top ${tier.pct}% worldwide</div>
      <div class="wprev-track" style="--tier:${tier.accent}"><i style="width:${(
        progress * 100
      ).toFixed(1)}%"></i></div>
      <div class="wprev-row"><span>${compact(week)} this week</span>${
        next ? `<i></i><span>${compact(Math.max(0, next.min - week))} to ${next.name}</span>` : ""
      }</div>
    </div>`;
  }

  if (id === "trend") {
    const trend = data.trend || [];
    const total = trend.reduce((sum, day) => sum + (Number(day.total) || 0), 0);
    const values = trend.map((day) => Number(day.total) || 0);
    return `<div class="wprev">
      <div class="wprev-big">${compact(total)}<span>tokens</span></div>
      <div class="wprev-row"><span>${money(
        trend.reduce((sum, day) => sum + (Number(day.cost) || 0), 0)
      )}</span><i></i><span>last ${values.length} days</span></div>
      <canvas class="wprev-spark" data-spark='${JSON.stringify(values)}'></canvas>
    </div>`;
  }

  if (id === "models") {
    const models = (data.models || []).filter((m) => Number(m.tokens) > 0).slice(0, 3);
    if (!models.length) return `<div class="wprev-empty">No model usage this month yet.</div>`;
    const max = Math.max(...models.map((m) => Number(m.tokens) || 0), 1);
    return `<div class="wprev">
      ${models
        .map((m) => {
          const name = String(m.model || "unknown").split("/").pop();
          return `<div class="wprev-bar">
            <span>${esc(name.length > 16 ? `${name.slice(0, 15)}…` : name)}</span>
            <b>${compact(m.tokens)}</b>
            <span class="wprev-track"><i style="width:${((Number(m.tokens) / max) * 100).toFixed(
              1
            )}%"></i></span>
          </div>`;
        })
        .join("")}
    </div>`;
  }

  // calendar
  const key = String(data.today?.day || "").slice(0, 7);
  const [year, mon] = key.split("-").map(Number);
  if (!year || !mon) return `<div class="wprev-empty">No calendar yet.</div>`;
  const count = new Date(year, mon, 0).getDate();
  const firstDow = new Date(year, mon - 1, 1).getDay();
  const byDay = new Map((data.month_days || []).map((d) => [d.day, Number(d.total) || 0]));
  const max = Math.max(1, ...[...byDay.values()]);
  const cells = [];
  for (let i = 0; i < firstDow; i += 1) cells.push(`<i class="pad"></i>`);
  for (let day = 1; day <= count; day += 1) {
    const iso = `${key}-${String(day).padStart(2, "0")}`;
    const tokens = byDay.get(iso) || 0;
    const heat = tokens > 0 ? 0.22 + 0.78 * Math.sqrt(tokens / max) : 0;
    const isToday = iso === data.today?.day;
    cells.push(
      `<i style="--heat:${heat.toFixed(2)}"${tokens ? ' class="on"' : ""}${
        isToday ? ' data-today="1"' : ""
      }></i>`
    );
  }
  return `<div class="wprev wprev-cal">
    <div class="wprev-heat">${cells.join("")}</div>
    <div class="wprev-cal-meta">
      <div class="wprev-cal-label">${esc(month.label || key)}</div>
      <div class="wprev-row">${compact(month.tokens)} tokens</div>
      <div class="wprev-row">${full(month.active_days)} active days</div>
    </div>
  </div>`;
}

async function pageWidgets(main) {
  main.innerHTML = `${pageHead(
    "Widgets",
    "Small cards that stay above every other window. Turn one on, drag it anywhere, and close it with the × on the card.",
    `<button class="btn" id="widgetsAll">${icon("widgets", 14)} Show all</button>
     <button class="btn ghost" id="widgetsNone">Hide all</button>`
  )}<div class="widget-page-grid mt-10" id="widgetGrid">${Array.from({ length: 6 })
    .map(() => `<div class="widget-tile is-loading"></div>`)
    .join("")}</div>`;

  const host = $("#widgetGrid", main);
  let widgets = [];
  let data = null;

  try {
    const [list, payload] = await Promise.all([api("/api/v1/widgets"), api("/api/v1/widget/data")]);
    widgets = list.widgets || [];
    data = payload;
  } catch {
    host.innerHTML = `<div class="surface card"><div class="empty"><p>Widgets are unavailable in this build.</p></div></div>`;
    [$("#widgetsAll", main), $("#widgetsNone", main)].forEach((b) => {
      if (b) b.disabled = true;
    });
    return;
  }

  let quiet = false;
  const tileFor = (id) => host.querySelector(`[data-widget-tile="${id}"]`);

  const setEnabled = async (id, on) => {
    const item = widgets.find((w) => w.id === id);
    if (!item) return;
    const tile = tileFor(id);
    const sw = tile?.querySelector(".switch");
    sw?.setAttribute("aria-checked", String(on));
    tile?.classList.toggle("on", on);
    try {
      await post(`/api/v1/widget?action=${on ? "open" : "close"}&id=${encodeURIComponent(id)}`);
      item.enabled = on;
      if (!quiet) {
        const copy = WIDGET_COPY[id] || { name: id };
        toast(on ? `${copy.name} pinned on screen` : `${copy.name} closed`);
      }
    } catch (error) {
      sw?.setAttribute("aria-checked", String(!on));
      tile?.classList.toggle("on", !on);
      toast(error.message || "The widget could not open", "warn");
    }
  };

  host.innerHTML = widgets
    .map((widget, index) => {
      const copy = WIDGET_COPY[widget.id] || { name: widget.id, note: "" };
      return `<article class="widget-tile${widget.enabled ? " on" : ""}" data-widget-tile="${widget.id}"
        style="animation-delay:${Math.min(index * 40, 200)}ms">
        <div class="widget-tile-preview">${widgetPreview(widget.id, data)}</div>
        <div class="widget-tile-foot">
          <div class="widget-tile-copy">
            <div class="widget-tile-name">${esc(copy.name)}</div>
            <div class="widget-tile-note">${esc(copy.note)}</div>
            <div class="widget-tile-size">${Math.round(widget.width)} × ${Math.round(
        widget.height
      )} · floats above every window</div>
          </div>
          <button class="switch" role="switch" aria-checked="${
            widget.enabled ? "true" : "false"
          }" aria-label="${esc(copy.name)} widget"></button>
        </div>
      </article>`;
    })
    .join("");

  host.querySelectorAll("[data-widget-tile]").forEach((tile) => {
    const id = tile.dataset.widgetTile;
    const sw = tile.querySelector(".switch");
    sw.onclick = () => setEnabled(id, sw.getAttribute("aria-checked") !== "true");
  });

  mountSparklines(host);

  const bulk = async (on) => {
    const buttons = [$("#widgetsAll", main), $("#widgetsNone", main)].filter(Boolean);
    buttons.forEach((b) => (b.disabled = true));
    quiet = true;
    try {
      for (const item of [...widgets]) {
        if (!!item.enabled === on) continue;
        await setEnabled(item.id, on);
      }
      toast(on ? "All six widgets are on screen" : "Widgets closed");
    } finally {
      quiet = false;
      buttons.forEach((b) => (b.disabled = false));
    }
  };

  $("#widgetsAll", main).onclick = () => bulk(true);
  $("#widgetsNone", main).onclick = () => bulk(false);
}

/* ---------------------------------------------------------------- settings */

async function pageSettings(main) {
  const boot = state.boot;
  const settings = boot.settings || {};
  const perf = boot.perf || {};
  main.innerHTML = pageHead("Settings", "Preferences, data and this build");

  main.innerHTML += `
    <div class="grid grid-2">
      <div class="surface card">
        <div class="card-head"><div class="card-title"><b>General</b></div></div>
        <div class="stack" style="gap:14px">
          ${settingRow(
            "Close to tray",
            "Closing the window keeps tracking in the background. Turn off to quit instead.",
            "close_to_tray",
            settings.close_to_tray
          )}
          ${settingRow(
            "Start with Windows",
            "Adds a per-user Run entry. No admin rights, removable at any time.",
            "start_with_windows",
            settings.start_with_windows
          )}
          <div class="flex between center gap-14">
            <div>
              <div style="font-size:13px">Background scan</div>
              <div class="faint" style="font-size:11.5px;margin-top:2px">
                Checks file timestamps and imports only what changed.
              </div>
            </div>
            <select id="scanMinutes" aria-label="Scan interval" style="width:110px">
              ${[1, 2, 3, 5, 10, 30, 60]
                .map(
                  (m) =>
                    `<option value="${m}" ${settings.auto_scan_minutes === m ? "selected" : ""}>${
                      m === 1 ? "Every minute" : `Every ${m} min`
                    }</option>`
                )
                .join("")}
            </select>
          </div>
        </div>
      </div>

      <div class="surface card">
        <div class="card-head"><div class="card-title"><b>Appearance</b></div></div>
        <div class="stack" style="gap:14px">
          <div class="flex between center">
            <div>
              <div style="font-size:13px">Accent</div>
              <div class="faint" style="font-size:11.5px;margin-top:2px">Highlights and charts.</div>
            </div>
            <div class="seg" role="group" aria-label="Accent colour">
              ${[
                ["violet", "#a78bfa"],
                ["blue", "#5b8cff"],
                ["cyan", "#5ef2d6"],
              ]
                .map(
                  ([id, color]) =>
                    `<button data-accent="${id}" aria-pressed="${
                      (settings.accent || "violet") === id
                    }" aria-label="${id}"><span style="display:inline-block;width:10px;height:10px;border-radius:50%;background:${color};margin-right:5px;vertical-align:-1px"></span>${id}</button>`
                )
                .join("")}
            </div>
          </div>
          ${settingRow(
            "Reduce motion",
            "Stops decorative motion. Charts still update.",
            "reduce_motion",
            settings.reduce_motion
          )}
        </div>
      </div>

      <div class="surface card" id="bgCard">
        <div class="card-head">
          <div class="card-title"><b>Background</b></div>
          <div class="card-meta" id="bgHint">Plain colour</div>
        </div>
        <div class="stack" style="gap:13px">
          <div class="flex between center gap-14">
            <div>
              <div style="font-size:13px">Window colour</div>
              <div class="faint" style="font-size:11.5px;margin-top:2px">Fills the whole window, sidebar included.</div>
            </div>
            <div class="bg-swatches" role="group" aria-label="Background colour">
              ${[
                ["#0a0a0e", "Charcoal"],
                ["#0f1622", "Midnight"],
                ["#0b1a16", "Pine"],
                ["#1a1024", "Plum"],
                ["#1f1510", "Umber"],
              ]
                .map(
                  ([color, name]) =>
                    `<button class="swatch" data-bg-color="${color}" style="background:${color}" aria-pressed="${
                      (settings.bg_kind === "color" || !settings.bg_kind) &&
                      (settings.bg_color || "#0a0a0e").toLowerCase() === color
                    }" aria-label="${name}" title="${name}"></button>`
                )
                .join("")}
              <input type="color" id="bgCustom" value="${esc(
                settings.bg_color || "#0a0a0e"
              )}" aria-label="Custom background colour" title="Custom colour">
            </div>
          </div>

          <div class="bg-drop" id="bgDrop">
            <div>
              <div style="font-size:13px">Image, GIF or video</div>
              <div class="hintline">PNG, JPG, WebP, GIF, MP4 or WebM · up to 48 MB</div>
            </div>
            <button class="btn sm" id="bgPick">${icon("folder", 12)} Choose file</button>
            <input type="file" id="bgFile" class="hidden"
              accept="image/png,image/jpeg,image/webp,image/gif,video/mp4,video/webm">
          </div>

          <div class="flex between center gap-14">
            <label for="bgDim" style="font-size:13px">Dim</label>
            <div class="flex center gap-10">
              <output class="faint tnum" id="bgDimValue" for="bgDim"
                style="font-size:11.5px;width:36px;text-align:right">${Math.round(
                  (settings.bg_dim ?? 0.3) * 100
                )}%</output>
              <input type="range" id="bgDim" min="0" max="90" step="5"
                value="${Math.round((settings.bg_dim ?? 0.3) * 100)}" aria-label="Background dim"
                ${settings.bg_kind === "image" || settings.bg_kind === "video" ? "" : "disabled"}>
            </div>
          </div>

          <div class="flex gap-6" style="flex-wrap:wrap">
            <button class="btn sm" id="bgClear" ${
              settings.bg_kind === "image" || settings.bg_kind === "video" ? "" : "disabled"
            }>${icon("x", 12)} Remove background</button>
          </div>
        </div>
      </div>

      <div class="surface card">
        <div class="card-head"><div class="card-title"><b>Data</b></div><div class="card-meta">${(boot.db_bytes / 1048576).toFixed(1)} MB</div></div>
        <div class="stack" style="gap:11px;font-size:12.5px">
          <div class="flex between"><span class="muted">Usage rows</span><span class="tnum">${full(boot.rows)}</span></div>
          <div class="flex between"><span class="muted">History</span><span class="tnum">${esc(
            boot.first_day || "—"
          )} → ${esc(boot.last_day || "—")}</span></div>
          <div class="flex between"><span class="muted">Pricing entries</span><span class="tnum">${boot.pricing.models} models${
    boot.pricing.overrides ? ` (${boot.pricing.overrides} custom)` : ""
  }</span></div>
          <div class="flex gap-6" style="margin-top:4px;flex-wrap:wrap">
            <button class="btn sm" data-open-folder="data">${icon("folder", 12)} Open data folder</button>
            <button class="btn sm" data-open-folder="exports">${icon("folder", 12)} Open exports</button>
            <button class="btn sm" data-open-folder="pricing">${icon("cost", 12)} Pricing file</button>
            <button class="btn sm" id="forceRescan">${icon("refresh", 12)} Reimport everything</button>
          </div>
        </div>
      </div>

      <div class="surface card">
        <div class="card-head"><div class="card-title"><b>This build</b></div><div class="card-meta">v${esc(
          boot.version
        )}</div></div>
        <div class="stack" style="gap:11px;font-size:12.5px">
          <div class="flex between"><span class="muted">Process memory</span><span class="tnum">${perf.rss_mb ?? "—"} MB</span></div>
          <div class="flex between"><span class="muted">Peak memory</span><span class="tnum">${perf.peak_mb ?? "—"} MB</span></div>
          <div class="flex between"><span class="muted">Last scan</span><span class="tnum">${
            boot.scan.last_ms ? `${boot.scan.last_ms} ms` : "—"
          }</span></div>
          <div class="flex between"><span class="muted">Uptime</span><span class="tnum">${duration(
            (perf.uptime_s || 0) * 1000
          )}</span></div>
          <div class="flex between"><span class="muted">WebView2</span><span class="tnum">system runtime</span></div>
          <p class="faint" style="font-size:11px;line-height:1.5;margin-top:2px">
            Memory is the Rust process only; WebView2 runs in its own processes and is counted in Task Manager.
          </p>
        </div>
      </div>

      <div class="surface card" id="updateCard">
        <div class="card-head">
          <div class="card-title"><b>Updates</b></div>
          <div class="card-meta">v${esc(boot.version)}</div>
        </div>
        <div class="stack" style="gap:12px">
          ${settingRow(
            "Check automatically",
            "Asks GitHub for the latest release every six hours, then downloads it. Installing still takes one click.",
            "auto_update",
            settings.auto_update !== false
          )}
          <div class="update-status" id="updateStatus" aria-live="polite">${updateLine(boot.update)}</div>
          <div class="flex gap-6" style="flex-wrap:wrap">
            <button class="btn sm" id="updateCheck">${icon("refresh", 12)} Check now</button>
            <button class="btn sm primary" id="updateInstall" ${
              updateReady(boot.update) ? "" : "hidden"
            }>${icon("download", 12)} Install v${esc(boot.update?.version || "")}</button>
          </div>
        </div>
      </div>

      <div class="surface card">
        <div class="card-head">
          <div class="card-title"><b>Privacy</b></div>
          <div class="card-meta">${icon("shield", 12)} local only</div>
        </div>
        <div class="stack" style="gap:10px;font-size:12.5px">
          <div class="flex gap-10"><span class="faint">${icon("check", 13)}</span><span>Only counts, model names, timestamps, session ids and project folders are read.</span></div>
          <div class="flex gap-10"><span class="faint">${icon("check", 13)}</span><span>Prompts, responses, source code and credentials are never stored.</span></div>
          <div class="flex gap-10"><span class="faint">${icon("check", 13)}</span><span>No account, no upload, no telemetry. Everything stays in <span class="mono">%LOCALAPPDATA%\\TokGlass</span>.</span></div>
          <div class="flex gap-10"><span class="faint">${icon("check", 13)}</span><span>No hooks are installed in any agent, so there is nothing to uninstall. The only registry write is the optional start-with-Windows entry.</span></div>
        </div>
      </div>
    </div>`;

  applyBackground(backgroundFromSettings(settings));

  $$("[data-toggle-setting]", main).forEach((btn) => {
    btn.onclick = async () => {
      const key = btn.dataset.toggleSetting;
      const next = btn.getAttribute("aria-checked") !== "true";
      btn.setAttribute("aria-checked", String(next));
      await saveSetting({ [key]: next });
      if (key === "reduce_motion") {
        document.body.classList.toggle("reduce-motion", next);
        applyBackground(backgroundFromSettings(state.boot?.settings || {}));
      }
      if (key === "close_to_tray") toast(next ? "Closing will keep TokGlass in the tray" : "Closing will quit");
    };
  });
  $$("[data-accent]", main).forEach((btn) => {
    btn.onclick = async () => {
      const accent = btn.dataset.accent;
      document.documentElement.dataset.accent = accent;
      $$("[data-accent]", main).forEach((b) =>
        b.setAttribute("aria-pressed", String(b.dataset.accent === accent))
      );
      await saveSetting({ accent });
      toast(`${accent} accent`);
    };
  });

  initBackgroundSettings(main);

  $("#scanMinutes", main).onchange = async (e) => {
    await saveSetting({ auto_scan_minutes: Number(e.target.value) });
    toast("Scan interval saved");
  };
  $$("[data-open-folder]", main).forEach((btn) => {
    btn.onclick = () => post(`/api/v1/open?what=${btn.dataset.openFolder}`);
  });
  $("#forceRescan", main).onclick = async () => {
    await post("/api/v1/agents/rescan");
    toast("Reimport started");
    watchScan(async () => {
      state.boot = await api("/api/v1/bootstrap");
      render();
    });
  };

  $("#updateCheck", main).onclick = async (event) => {
    const button = event.currentTarget;
    button.disabled = true;
    try {
      await post("/api/v1/update/check");
      applyUpdateState(main, { ...(state.boot.update || {}), checking: true });
      for (let i = 0; i < 60; i += 1) {
        await new Promise((resolve) => setTimeout(resolve, 1500));
        const update = await api("/api/v1/update");
        applyUpdateState(main, update);
        if (!update.checking) break;
      }
    } catch (error) {
      applyUpdateState(main, {
        ...(state.boot.update || {}),
        checking: false,
        error: error.message,
      });
    } finally {
      button.disabled = false;
    }
  };

  $("#updateInstall", main).onclick = async () => {
    toast("Opening the installer. TokGlass will close for a moment.");
    try {
      await post("/api/v1/update/install");
    } catch {
      /* the host quits before the response lands */
    }
  };
}

function updateReady(update) {
  return !!(update && update.available && update.downloaded);
}

function updateLine(update = {}) {
  if (update.checking) {
    return `<span class="update-spin" aria-hidden="true"></span><span>Checking GitHub…</span>`;
  }
  if (update.error) {
    return `${icon("warning", 12)}<span>${esc(update.error)}</span>`;
  }
  if (update.available) {
    if (update.downloaded) {
      return `${icon("check", 12)}<span>v${esc(update.version)} is downloaded and ready to install.</span>`;
    }
    if (update.download_error) {
      return `${icon("warning", 12)}<span>v${esc(update.version)} found, but the download failed: ${esc(
        update.download_error
      )}</span>`;
    }
    return `<span class="update-spin" aria-hidden="true"></span><span>Downloading v${esc(
      update.version
    )}…</span>`;
  }
  if (update.checked_at) {
    return `${icon("check", 12)}<span>Up to date · checked ${ago(update.checked_at)}</span>`;
  }
  return `<span>Not checked yet.</span>`;
}

function applyUpdateState(root, update) {
  if (!update) return;
  if (state.boot) state.boot.update = update;
  const line = $("#updateStatus", root);
  if (line) line.innerHTML = updateLine(update);
  const install = $("#updateInstall", root);
  if (install) {
    const ready = updateReady(update);
    install.hidden = !ready;
    if (ready) install.innerHTML = `${icon("download", 12)} Install v${esc(update.version)}`;
  }
}

function settingRow(title, note, key, value) {
  return `<div class="flex between center gap-14">
    <div>
      <div style="font-size:13px">${title}</div>
      <div class="faint" style="font-size:11.5px;margin-top:2px;max-width:330px">${note}</div>
    </div>
    <button class="switch" role="switch" aria-checked="${value ? "true" : "false"}"
      aria-label="${title}" data-toggle-setting="${key}"></button>
  </div>`;
}

function markBackgroundSettings(root, settings) {  const color = (settings.bg_color || "#0a0a0e").toLowerCase();
  $$("[data-bg-color]", root).forEach((btn) =>
    btn.setAttribute(
      "aria-pressed",
      String(settings.bg_kind === "color" && btn.dataset.bgColor === color)
    )
  );
  const custom = $("#bgCustom", root);
  if (custom) custom.value = color;
  const dim = $("#bgDim", root);
  if (dim) dim.value = String(Math.round((settings.bg_dim ?? 0.3) * 100));
  const out = $("#bgDimValue", root);
  if (out) out.textContent = `${Math.round((settings.bg_dim ?? 0.3) * 100)}%`;
  const media = settings.bg_kind === "image" || settings.bg_kind === "video";
  if (dim) dim.disabled = !media;
  const clear = $("#bgClear", root);
  if (clear) clear.disabled = !media;
}

function initBackgroundSettings(main) {
  const apply = (settings) => {
    if (!settings) return;
    state.boot.settings = settings;
    applyBackground(backgroundFromSettings(settings));
    markBackgroundSettings(main, settings);
  };

  $$("[data-bg-color]", main).forEach((btn) => {
    btn.onclick = async () => {
      const saved = await saveSetting({ bg_kind: "color", bg_color: btn.dataset.bgColor });
      if (!saved) return;
      apply(saved);
      toast("Background colour set");
    };
  });

  $("#bgCustom", main).onchange = async (event) => {
    const saved = await saveSetting({ bg_kind: "color", bg_color: event.target.value });
    if (saved) apply(saved);
  };

  $("#bgDim", main).oninput = (event) => {
    const value = Number(event.target.value) / 100;
    $("#bgDimValue", main).textContent = `${event.target.value}%`;
    applyBackground({ ...backgroundFromSettings(state.boot.settings || {}), dim: value });
  };
  $("#bgDim", main).onchange = async (event) => {
    const saved = await saveSetting({ bg_dim: Number(event.target.value) / 100 });
    if (saved) apply(saved);
  };

  const button = $("#bgPick", main);
  const input = $("#bgFile", main);
  const dropZone = $("#bgDrop", main);
  const upload = async (file) => {
    if (!file) return;
    const ext = (file.name.split(".").pop() || "").toLowerCase();
    if (!["png", "jpg", "jpeg", "webp", "gif", "mp4", "webm"].includes(ext)) {
      return toast("Use a PNG, JPG, WebP, GIF, MP4 or WebM file", "warn");
    }
    if (file.size > 48 * 1024 * 1024) return toast("That file is larger than 48 MB", "warn");
    button.disabled = true;
    button.textContent = "Uploading…";
    try {
      const res = await fetch(`/api/v1/background?ext=${encodeURIComponent(ext)}`, {
        method: "POST",
        headers: { "Content-Type": "application/octet-stream" },
        body: file,
      });
      const data = await res.json().catch(() => null);
      if (!res.ok) throw new Error(data?.error || `Upload failed (${res.status})`);
      apply(data);
      toast("Background saved");
    } catch (error) {
      toast(error.message || "Upload failed", "warn");
    } finally {
      button.disabled = false;
      button.innerHTML = `${icon("folder", 12)} Choose file`;
      input.value = "";
    }
  };

  button.onclick = () => input.click();
  input.onchange = () => upload(input.files && input.files[0]);
  ["dragenter", "dragover"].forEach((name) =>
    dropZone.addEventListener(name, (event) => {
      event.preventDefault();
      dropZone.classList.add("drag");
    })
  );
  ["dragleave", "drop"].forEach((name) =>
    dropZone.addEventListener(name, (event) => {
      event.preventDefault();
      dropZone.classList.remove("drag");
    })
  );
  dropZone.addEventListener("drop", (event) => upload(event.dataTransfer?.files?.[0]));

  $("#bgClear", main).onclick = async () => {
    try {
      const saved = await post("/api/v1/background/clear");
      apply(saved);
      toast("Background removed");
    } catch (error) {
      toast(error.message, "warn");
    }
  };
}

async function saveSetting(patch) {
  try {
    const next = await post("/api/v1/settings", patch);
    if (state.boot) state.boot.settings = next;
    return next;
  } catch (error) {
    toast(error.message, "warn");
    return null;
  }
}

/* ------------------------------------------------------------------ window */

function initWindowControls() {
  const chrome = {
    minimize: () => post("/api/v1/window?action=minimize"),
    maximize: () => post("/api/v1/window?action=maximize"),
    close: () => post("/api/v1/window?action=close"),
    drag: () => fetch("/api/v1/window?action=drag", { method: "POST" }).catch(() => {}),
  };
  $("#winMin").onclick = chrome.minimize;
  $("#winMax").onclick = chrome.maximize;
  $("#winClose").onclick = chrome.close;

  const bar = $(".titlebar");
  // Drag from the loopback API in every case. The declarative
  // data-tauri-drag-region attribute only reacts when the element under the
  // cursor is the one carrying it, so children (wordmark, status, logo) silently
  // swallowed the drag. One explicit handler covers the whole bar.
  bar.addEventListener("pointerdown", (event) => {
    if (event.button !== 0) return;
    if (event.target.closest(".winbtn")) return;
    if (event.target.closest("a, input, textarea, select, button")) return;
    event.preventDefault();
    chrome.drag();
  });
  bar.addEventListener("dblclick", (event) => {
    if (event.target.closest(".winbtn")) return;
    chrome.maximize();
  });
}

/* -------------------------------------------------------------------- boot */

export async function boot() {
  initBackdrop();
  initWindowControls();

  try {
    state.boot = await api("/api/v1/bootstrap");
  } catch (error) {
    $("#main").innerHTML = errorState(error.message, () => location.reload());
    return;
  }

  const settings = state.boot.settings || {};
  document.documentElement.dataset.accent = settings.accent || "violet";
  document.body.classList.toggle("reduce-motion", !!settings.reduce_motion);
  applyBackground(backgroundFromSettings(settings));

  render();
  window.addEventListener("hashchange", render);

  // The server rescans on its own schedule. Poll a tiny status payload while
  // the window is visible and redraw in place when a scan actually added data.
  const refreshStatus = async () => {
    if (nativeHidden || document.hidden) return;
    try {
      const status = await api("/api/v1/status");
      const previousAt = state.boot?.scan?.last_at || 0;
      const previousRows = state.boot?.rows || 0;
      if (state.boot) {
        state.boot.rows = status.rows;
        state.boot.scan.scanning = status.scanning;
        state.boot.scan.error = status.error;
        state.boot.scan.last_ms = status.last_ms;
        state.boot.scan.last_at = status.last_at;
      }
      updateStatusChip();
      updateSideScan();
      if (state.route === "settings") {
        try {
          applyUpdateState(document, await api("/api/v1/update"));
        } catch {
          /* the check will report its own error */
        }
      }
      if (status.last_at && status.last_at !== previousAt && status.rows !== previousRows) {
        softRefresh();
      }
    } catch {
      /* offline for a moment */
    }
  };
  window.addEventListener("focus", refreshStatus);
  // The native shell fires these when the window goes to / comes back from the tray.
  window.addEventListener("tg-native-shown", () => {
    nativeHidden = false;
    refreshStatus();
  });
  window.addEventListener("tg-native-hidden", () => {
    nativeHidden = true;
  });
  setInterval(refreshStatus, 15000);
}

boot();
