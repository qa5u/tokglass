// Small canvas charts. No library, no layout thrash: each chart draws once per
// data change and once per resize.

const accent = () =>
  getComputedStyle(document.documentElement).getPropertyValue("--accent").trim() || "#a78bfa";
const accent2 = () =>
  getComputedStyle(document.documentElement).getPropertyValue("--accent-2").trim() || "#5b8cff";

function setup(canvas) {
  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const cssW = canvas.clientWidth || 300;
  const cssH = canvas.clientHeight || 120;
  const w = Math.round(cssW * dpr);
  const h = Math.round(cssH * dpr);
  if (canvas.width !== w || canvas.height !== h) {
    canvas.width = w;
    canvas.height = h;
  }
  const ctx = canvas.getContext("2d");
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, cssW, cssH);
  return { ctx, w: cssW, h: cssH };
}

/** Charts are pictures of data that is also printed in the cards; give each one
 *  a text alternative instead of leaving it silent to a screen reader. */
function describe(canvas, text) {
  if (!text) return;
  canvas.setAttribute("role", "img");
  canvas.setAttribute("aria-label", text);
}

function roundedTop(ctx, x, y, w, h, r) {
  const radius = Math.min(r, w / 2, h);
  ctx.beginPath();
  ctx.moveTo(x, y + h);
  ctx.lineTo(x, y + radius);
  ctx.quadraticCurveTo(x, y, x + radius, y);
  ctx.lineTo(x + w - radius, y);
  ctx.quadraticCurveTo(x + w, y, x + w, y + radius);
  ctx.lineTo(x + w, y + h);
  ctx.closePath();
}

/** Smooth area chart with hover crosshair. */
export function areaChart(canvas, points, opts = {}) {
  const tip = opts.tip;
  describe(canvas, opts.summary);
  const { ctx, w, h } = setup(canvas);
  if (!points.length) return;

  const padT = 8;
  const padB = opts.labels ? 16 : 4;
  const innerH = h - padT - padB;
  const values = points.map((p) => p.value);
  const max = Math.max(...values, 1);
  const n = points.length;
  const x = (i) => (n === 1 ? w / 2 : (i / (n - 1)) * w);
  const y = (v) => padT + innerH - (v / max) * innerH;

  const stroke = accent();
  const fill = accent2();

  // area
  const grad = ctx.createLinearGradient(0, padT, 0, h);
  grad.addColorStop(0, hexA(stroke, 0.30));
  grad.addColorStop(0.65, hexA(fill, 0.10));
  grad.addColorStop(1, hexA(fill, 0));
  ctx.beginPath();
  ctx.moveTo(x(0), y(points[0].value));
  for (let i = 1; i < n; i++) {
    const px = x(i - 1);
    const cx = x(i);
    const mid = (px + cx) / 2;
    ctx.bezierCurveTo(mid, y(points[i - 1].value), mid, y(points[i].value), cx, y(points[i].value));
  }
  ctx.lineTo(x(n - 1), h - padB);
  ctx.lineTo(x(0), h - padB);
  ctx.closePath();
  ctx.fillStyle = grad;
  ctx.fill();

  // line
  ctx.beginPath();
  ctx.moveTo(x(0), y(points[0].value));
  for (let i = 1; i < n; i++) {
    const px = x(i - 1);
    const cx = x(i);
    const mid = (px + cx) / 2;
    ctx.bezierCurveTo(mid, y(points[i - 1].value), mid, y(points[i].value), cx, y(points[i].value));
  }
  ctx.strokeStyle = stroke;
  ctx.lineWidth = 1.8;
  ctx.lineJoin = "round";
  ctx.stroke();

  // x labels: first, middle, last
  if (opts.labels) {
    ctx.fillStyle = "rgba(237,236,245,0.34)";
    ctx.font = "10px 'Segoe UI', system-ui, sans-serif";
    ctx.textBaseline = "bottom";
    const picks = n <= 2 ? [0, n - 1] : [0, Math.floor((n - 1) / 2), n - 1];
    for (const i of picks) {
      const label = opts.labels[i] || "";
      ctx.textAlign = i === 0 ? "left" : i === n - 1 ? "right" : "center";
      ctx.fillText(label, x(i), h);
    }
  }

  // hover
  if (tip) {
    const host = canvas.parentElement;
    let marker = null;
    const drawHover = (index) => {
      const { ctx: c } = setup(canvas);
      // redraw base
      areaChart(canvas, points, { ...opts, tip: null });
      const c2 = canvas.getContext("2d");
      const px = x(index);
      const py = y(points[index].value);
      c2.strokeStyle = "rgba(255,255,255,0.16)";
      c2.lineWidth = 1;
      c2.beginPath();
      c2.moveTo(px, padT);
      c2.lineTo(px, h - padB);
      c2.stroke();
      c2.beginPath();
      c2.arc(px, py, 3.2, 0, Math.PI * 2);
      c2.fillStyle = stroke;
      c2.fill();
      c2.lineWidth = 1.5;
      c2.strokeStyle = "rgba(10,10,16,0.9)";
      c2.stroke();
      if (marker) marker.remove();
    };
    const onMove = (event) => {
      const box = canvas.getBoundingClientRect();
      const rel = (event.clientX - box.left) / box.width;
      const index = Math.max(0, Math.min(n - 1, Math.round(rel * (n - 1))));
      drawHover(index);
      tip.classList.add("on");
      tip.style.left = `${x(index)}px`;
      tip.style.top = `${y(points[index].value)}px`;
      tip.innerHTML = opts.tipHtml ? opts.tipHtml(points[index]) : points[index].label;
    };
    const onLeave = () => {
      tip.classList.remove("on");
      areaChart(canvas, points, { ...opts, tip: null });
    };
    canvas.onmousemove = onMove;
    canvas.onmouseleave = onLeave;
    void host;
  }
}

/** Vertical bars, used for daily volume and the 24h histogram. */
export function barChart(canvas, points, opts = {}) {
  describe(canvas, opts.summary);
  const { ctx, w, h } = setup(canvas);
  if (!points.length) return;
  const tip = opts.tip;
  const padT = 6;
  const padB = opts.labels ? 15 : 3;
  const innerH = h - padT - padB;
  const values = points.map((p) => p.value);
  const max = Math.max(...values, 1);
  const n = points.length;
  const gap = n > 20 ? 1.2 : 3;
  const bw = Math.max(1.5, (w - gap * (n - 1)) / n);
  const base = h - padB;

  points.forEach((point, i) => {
    const bh = Math.max(point.value > 0 ? 1.6 : 0, (point.value / max) * innerH);
    const bx = i * (bw + gap);
    const highlight = opts.active === i;
    const grad = ctx.createLinearGradient(0, base - bh, 0, base);
    if (highlight) {
      grad.addColorStop(0, accent());
      grad.addColorStop(1, hexA(accent2(), 0.55));
    } else {
      grad.addColorStop(0, hexA(accent(), 0.85));
      grad.addColorStop(1, hexA(accent2(), 0.28));
    }
    ctx.fillStyle = grad;
    roundedTop(ctx, bx, base - bh, bw, bh, Math.min(3, bw / 2));
    ctx.fill();
  });

  if (opts.labels) {
    ctx.fillStyle = "rgba(237,236,245,0.34)";
    ctx.font = "10px 'Segoe UI', system-ui, sans-serif";
    ctx.textBaseline = "bottom";
    const step = Math.ceil(n / 6);
    for (let i = 0; i < n; i += step) {
      const label = opts.labels[i];
      if (!label) continue;
      ctx.textAlign = i === 0 ? "left" : "center";
      ctx.fillText(label, i * (bw + gap) + bw / 2, h);
    }
  }

  if (tip) {
    canvas.onmousemove = (event) => {
      const box = canvas.getBoundingClientRect();
      const rel = (event.clientX - box.left) / box.width;
      const index = Math.max(0, Math.min(n - 1, Math.floor(rel * n)));
      tip.classList.add("on");
      tip.style.left = `${index * (bw + gap) + bw / 2}px`;
      tip.style.top = `${base - (values[index] / max) * innerH}px`;
      tip.innerHTML = opts.tipHtml ? opts.tipHtml(points[index]) : points[index].label;
      if (opts.onHover) opts.onHover(index);
    };
    canvas.onmouseleave = () => {
      tip.classList.remove("on");
      if (opts.onHover) opts.onHover(-1);
    };
  }
}

/** Tiny inline trend, no axes. */
export function sparkline(canvas, values, opts = {}) {
  const { ctx, w, h } = setup(canvas);
  if (!values.length) return;
  const max = Math.max(...values, 1);
  const min = Math.min(...values, 0);
  const span = max - min || 1;
  const n = values.length;
  const x = (i) => (n === 1 ? w / 2 : (i / (n - 1)) * w);
  const y = (v) => h - 2 - ((v - min) / span) * (h - 4);

  ctx.beginPath();
  ctx.moveTo(x(0), y(values[0]));
  for (let i = 1; i < n; i++) {
    const px = x(i - 1);
    const cx = x(i);
    const mid = (px + cx) / 2;
    ctx.bezierCurveTo(mid, y(values[i - 1]), mid, y(values[i]), cx, y(values[i]));
  }
  ctx.strokeStyle = opts.color || accent();
  ctx.lineWidth = 1.4;
  ctx.lineJoin = "round";
  ctx.stroke();

  if (opts.fill !== false) {
    ctx.lineTo(x(n - 1), h);
    ctx.lineTo(x(0), h);
    ctx.closePath();
    const grad = ctx.createLinearGradient(0, 0, 0, h);
    grad.addColorStop(0, hexA(opts.color || accent(), 0.28));
    grad.addColorStop(1, hexA(opts.color || accent(), 0));
    ctx.fillStyle = grad;
    ctx.fill();
  }
}

/** Rounded ring, used for share of voice. */
export function ring(canvas, segments) {
  describe(canvas, segments.map((s) => `${s.label || "segment"} ${Math.round(s.value)}`).join(", "));
  const { ctx, w, h } = setup(canvas);
  const total = segments.reduce((s, x) => s + x.value, 0) || 1;
  const cx = w / 2;
  const cy = h / 2;
  const r = Math.min(w, h) / 2 - 6;
  const line = Math.max(6, r * 0.26);
  let angle = -Math.PI / 2;
  ctx.lineCap = "round";
  for (const segment of segments) {
    const sweep = (segment.value / total) * Math.PI * 2;
    if (sweep <= 0.0001) continue;
    ctx.beginPath();
    ctx.arc(cx, cy, r, angle + 0.02, angle + sweep - 0.02);
    ctx.strokeStyle = segment.color;
    ctx.lineWidth = line;
    ctx.stroke();
    angle += sweep;
  }
}

export function hexA(color, alpha) {
  const c = color.trim();
  if (c.startsWith("#")) {
    const hex = c.length === 4 ? c.replace(/./g, (ch) => ch + ch).slice(1) : c.slice(1);
    const r = parseInt(hex.slice(0, 2), 16);
    const g = parseInt(hex.slice(2, 4), 16);
    const b = parseInt(hex.slice(4, 6), 16);
    return `rgba(${r},${g},${b},${alpha})`;
  }
  return c;
}
