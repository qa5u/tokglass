// One widget window, driven by ?id=. Everything is rendered from a single
// /api/v1/widget/data payload refreshed on a slow timer, so six open widgets
// cost six small fetches a minute and nothing else.

const kind = new URLSearchParams(location.search).get("id") || "today";
const root = document.getElementById("widget");
const titleEl = document.getElementById("wTitle");
const body = document.getElementById("wBody");

const TITLES = {
  today: "Today",
  month: "This month",
  rank: "Rank",
  trend: "Last 14 days",
  models: "Top models",
  calendar: "This month, day by day",
};

const TIERS = [
  { name: "Wanderer", min: 0, pct: 60, accent: "#c9ced9" },
  { name: "Shade", min: 25e6, pct: 25, accent: "#8ff0de" },
  { name: "Wraith", min: 150e6, pct: 10, accent: "#9cc8ff" },
  { name: "Phantom", min: 600e6, pct: 1, accent: "#d2b8ff" },
  { name: "Sovereign", min: 2.5e9, pct: 0.5, accent: "#ffb0b8" },
];

const esc = (v) =>
  String(v ?? "").replace(/[&<>"']/g, (c) => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&#39;" }[c]));

const number = (v) => Math.round(Number(v) || 0).toLocaleString("en-US");
const compact = (v) => {
  const n = Number(v) || 0;
  if (n >= 1e9) return `${(n / 1e9).toFixed(2)}B`;
  if (n >= 1e6) return `${(n / 1e6).toFixed(n >= 1e8 ? 1 : 2)}M`;
  if (n >= 1e3) return `${(n / 1e3).toFixed(n >= 1e5 ? 0 : 1)}K`;
  return String(Math.round(n));
};
const money = (v) => {
  const n = Number(v) || 0;
  if (!n) return "$0.00";
  return n < 1 ? `$${n.toFixed(3)}` : `$${n.toFixed(2)}`;
};
const dayLabel = (iso) => {
  const d = new Date(`${iso}T00:00:00`);
  return d.toLocaleDateString("en-US", { weekday: "short" });
};

titleEl.textContent = TITLES[kind] || "TokGlass";
root.dataset.kind = kind;

/* ------------------------------------------------------------------ drawing */

function sparkline(canvas, values) {
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const w = canvas.clientWidth || 240;
  const h = canvas.clientHeight || 34;
  canvas.width = Math.round(w * dpr);
  canvas.height = Math.round(h * dpr);
  const ctx = canvas.getContext("2d");
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, w, h);
  if (!values.length) return;
  const max = Math.max(...values, 1);
  const n = values.length;
  const x = (i) => (n === 1 ? w / 2 : (i / (n - 1)) * w);
  const y = (v) => h - 2 - (v / max) * (h - 6);
  const trace = () => {
    ctx.beginPath();
    ctx.moveTo(x(0), y(values[0]));
    for (let i = 1; i < n; i++) {
      const mid = (x(i - 1) + x(i)) / 2;
      ctx.bezierCurveTo(mid, y(values[i - 1]), mid, y(values[i]), x(i), y(values[i]));
    }
  };
  trace();
  ctx.lineTo(x(n - 1), h);
  ctx.lineTo(x(0), h);
  ctx.closePath();
  const grad = ctx.createLinearGradient(0, 0, 0, h);
  grad.addColorStop(0, "rgba(167,139,250,0.34)");
  grad.addColorStop(1, "rgba(94,242,214,0)");
  ctx.fillStyle = grad;
  ctx.fill();
  trace();
  ctx.strokeStyle = "#a78bfa";
  ctx.lineWidth = 1.6;
  ctx.lineJoin = "round";
  ctx.stroke();
}

/* ------------------------------------------------------------------ render */

function renderToday(data) {
  const today = data.today || {};
  const yesterday = data.yesterday || {};
  const delta = (today.tokens || 0) - (yesterday.tokens || 0);
  const pct = Number(yesterday.tokens) > 0 ? (delta / yesterday.tokens) * 100 : 0;
  const sign = delta >= 0 ? "+" : "−";
  body.innerHTML = `
    <div class="big">${compact(today.tokens)}<span class="unit">tokens</span></div>
    <div class="sub">
      <span>${money(today.cost)}</span>
      <span class="sep"></span>
      <span>${number(today.messages)} msgs</span>
      ${
        Number(yesterday.tokens) > 0
          ? `<span class="delta ${delta < 0 ? "down" : ""}">${sign}${Math.abs(pct).toFixed(0)}% vs yesterday</span>`
          : ""
      }
    </div>`;
}

function renderMonth(data) {
  const month = data.month || {};
  body.innerHTML = `
    <div class="big">${compact(month.tokens)}<span class="unit">tokens</span></div>
    <div class="sub">
      <span>${money(month.cost)}</span>
      <span class="sep"></span>
      <span>${number(month.active_days)} of ${number(month.days)} days active</span>
    </div>`;
}

function renderRank(data) {
  const week = Number(data.week?.tokens) || 0;
  let index = 0;
  for (let i = 0; i < TIERS.length; i += 1) if (week >= TIERS[i].min) index = i;
  const tier = TIERS[index];
  const next = TIERS[index + 1];
  const progress = next ? Math.min(1, (week - tier.min) / (next.min - tier.min)) : 1;
  body.innerHTML = `
    <div class="tier-name" style="color:${tier.accent}">${esc(tier.name)}</div>
    <span class="tier-pill">Top ${tier.pct}% worldwide</span>
    <div class="tier-track"><div class="tier-fill" style="width:${(progress * 100).toFixed(1)}%"></div></div>
    <div class="sub"><span>${compact(week)} tokens this week</span>${
      next ? `<span class="sep"></span><span>${compact(next.min - week)} to ${esc(next.name)}</span>` : ""
    }</div>`;
}

function renderTrend(data) {
  const trend = data.trend || [];
  const total = trend.reduce((sum, d) => sum + (Number(d.total) || 0), 0);
  body.innerHTML = `
    <div class="big">${compact(total)}<span class="unit">tokens</span></div>
    <div class="sub"><span>${money(trend.reduce((s, d) => s + (Number(d.cost) || 0), 0))}</span><span class="sep"></span><span>${esc(
      dayLabel(trend[0]?.day || new Date().toISOString().slice(0, 10))
    )} to today</span></div>
    <canvas class="spark" id="spark"></canvas>`;
  const canvas = body.querySelector("#spark");
  sparkline(canvas, trend.map((d) => Number(d.total) || 0));
}

function renderModels(data) {
  const models = (data.models || []).filter((m) => Number(m.tokens) > 0).slice(0, 4);
  if (!models.length) {
    body.innerHTML = `<div class="empty-state">No model usage this month yet.</div>`;
    return;
  }
  const max = Math.max(...models.map((m) => Number(m.tokens) || 0), 1);
  body.innerHTML = `<div class="bars">${models
    .map((m) => {
      const name = String(m.model || "unknown").split("/").pop();
      return `<div class="bar-row">
        <span title="${esc(m.model)}">${esc(name.length > 18 ? `${name.slice(0, 17)}…` : name)}</span>
        <b>${compact(m.tokens)}</b>
        <span class="bar-track"><span class="bar-fill" style="width:${((Number(m.tokens) / max) * 100).toFixed(1)}%"></span></span>
      </div>`;
    })
    .join("")}</div>`;
}

function renderCalendar(data) {
  const days = data.month_days || [];
  const today = data.today?.day;
  const values = days.map((d) => Number(d.total) || 0);
  const max = Math.max(...values, 1);
  // Pad the grid so the first column is the weekday of the first day.
  const first = days[0]?.day;
  const pad = first ? new Date(`${first}T00:00:00`).getDay() : 0;
  const cells = [];
  for (let i = 0; i < pad; i += 1) cells.push(`<i style="visibility:hidden"></i>`);
  for (const d of days) {
    const value = Number(d.total) || 0;
    const strength = value > 0 ? 0.25 + 0.75 * Math.sqrt(value / max) : 0;
    const on = value > 0 ? " class=\"on\"" : "";
    const style = value > 0 ? ` style="opacity:${strength.toFixed(2)}"` : "";
    const isToday = d.day === today ? ' data-today="1"' : "";
    cells.push(`<i${on}${style}${isToday} title="${esc(d.day)} · ${compact(value)} tokens"></i>`);
  }
  body.innerHTML = `
    <div class="heat">${cells.join("")}</div>
    <div class="heat-legend"><span>${esc(data.month?.label || "")}</span><span class="sep"></span><span>${compact(
      data.month?.tokens
    )} tokens</span></div>`;
  body.querySelectorAll("i[data-today]").forEach((cell) => cell.classList.add("today"));
}

const RENDER = {
  today: renderToday,
  month: renderMonth,
  rank: renderRank,
  trend: renderTrend,
  models: renderModels,
  calendar: renderCalendar,
};

/* -------------------------------------------------------------------- data */

let data = null;
let timer = null;

async function load() {
  try {
    const res = await fetch("/api/v1/widget/data", { cache: "no-store" });
    if (!res.ok) throw new Error(`http ${res.status}`);
    data = await res.json();
    (RENDER[kind] || renderToday)(data);
  } catch (err) {
    body.innerHTML = `<div class="empty-state">TokGlass is not answering.<br>${esc(err.message)}</div>`;
  }
}

function start() {
  load();
  if (timer) clearInterval(timer);
  timer = setInterval(load, 20000);
  document.addEventListener("visibilitychange", () => {
    if (!document.hidden) load();
  });
  window.addEventListener("resize", () => {
    if (data && (kind === "trend")) renderTrend(data);
  });
}

/* --------------------------------------------------------------- interaction */

document.getElementById("wClose").addEventListener("click", async (event) => {
  event.stopPropagation();
  try {
    await fetch(`/api/v1/widget?action=close&id=${encodeURIComponent(kind)}`, { method: "POST" });
  } catch {}
  window.close();
});

// The whole card is a titlebar: press and drag starts a native window drag.
root.addEventListener("pointerdown", (event) => {
  if (event.button !== 0) return;
  if (event.target.closest("button, a, input, canvas")) return;
  fetch(`/api/v1/widget?action=drag&id=${encodeURIComponent(kind)}`, { method: "POST" }).catch(() => {});
});

document.addEventListener("contextmenu", (event) => event.preventDefault());

start();
