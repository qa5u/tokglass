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

/** Charts redraw on their own when their box changes, so a maximised or resized
 *  window never shows a stretched picture with a misplaced tooltip. */
function autoRedraw(canvas, paint) {
  if (typeof ResizeObserver === "undefined") return;
  if (canvas.__tgObserver) canvas.__tgObserver.disconnect();
  const observer = new ResizeObserver(() => {
    if (canvas.clientWidth > 0 && canvas.clientHeight > 0) paint();
  });
  observer.observe(canvas);
  canvas.__tgObserver = observer;
}

/** Tooltip position in the tip host's own coordinates, so it lines up no matter
 *  how the canvas is laid out. */
function placeTip(tip, canvas, x, y) {
  const box = canvas.getBoundingClientRect();
  const host = tip.offsetParent || canvas.parentElement;
  const hostBox = host ? host.getBoundingClientRect() : box;
  const left = box.left - hostBox.left + x;
  const top = box.top - hostBox.top + y;
  tip.style.left = `${Math.max(4, Math.min(hostBox.width - 12, left))}px`;
  tip.style.top = `${Math.max(4, Math.min(hostBox.height - 12, top))}px`;
}

/** Charts draw themselves in once, then repaint instantly on resize or hover. */
const reducedMotion = () =>
  (document.body && document.body.classList.contains("reduce-motion")) ||
  (window.matchMedia && matchMedia("(prefers-reduced-motion: reduce)").matches);

function drawIn(canvas, paint, setProgress) {
  if (canvas.__tgSeen || reducedMotion()) {
    canvas.__tgSeen = true;
    setProgress(1);
    return;
  }
  canvas.__tgSeen = true;
  const started = performance.now();
  const step = (now) => {
    const p = Math.min(1, (now - started) / 700);
    setProgress(1 - Math.pow(1 - p, 3));
    paint();
    if (p < 1) requestAnimationFrame(step);
  };
  setProgress(0);
  paint();
  requestAnimationFrame(step);
}

/** Smooth area chart with hover crosshair. */
export function areaChart(canvas, points, opts = {}) {
  const tip = opts.tip;
  describe(canvas, opts.summary);
  if (!points.length) return;

  const padT = 8;
  const padB = opts.labels ? 16 : 4;
  const n = points.length;
  const values = points.map((p) => p.value);
  const max = Math.max(...values, 1);
  let hover = -1;
  let geom = null;
  let reveal = 1;

  const paint = () => {
    if (!canvas.clientWidth || !canvas.clientHeight) return;
    const { ctx, w, h } = setup(canvas);
    const innerH = h - padT - padB;
    const x = (i) => (n === 1 ? w / 2 : (i / (n - 1)) * w);
    const y = (v) => padT + innerH - (v / max) * innerH;
    geom = { w, h, x, y };

    const stroke = accent();
    const fill = accent2();

    const grad = ctx.createLinearGradient(0, padT, 0, h);
    grad.addColorStop(0, hexA(stroke, 0.30));
    grad.addColorStop(0.65, hexA(fill, 0.10));
    grad.addColorStop(1, hexA(fill, 0));

    const trace = () => {
      ctx.beginPath();
      ctx.moveTo(x(0), y(points[0].value));
      for (let i = 1; i < n; i++) {
        const px = x(i - 1);
        const cx = x(i);
        const mid = (px + cx) / 2;
        ctx.bezierCurveTo(mid, y(points[i - 1].value), mid, y(points[i].value), cx, y(points[i].value));
      }
    };

    ctx.save();
    if (reveal < 1) {
      ctx.beginPath();
      ctx.rect(0, 0, Math.max(1, w * reveal), h);
      ctx.clip();
    }

    trace();
    ctx.lineTo(x(n - 1), h - padB);
    ctx.lineTo(x(0), h - padB);
    ctx.closePath();
    ctx.fillStyle = grad;
    ctx.fill();

    trace();
    ctx.strokeStyle = stroke;
    ctx.lineWidth = 1.8;
    ctx.lineJoin = "round";
    ctx.stroke();
    ctx.restore();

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

    if (hover >= 0 && hover < n) {
      const px = x(hover);
      const py = y(points[hover].value);
      ctx.strokeStyle = "rgba(255,255,255,0.16)";
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.moveTo(px, padT);
      ctx.lineTo(px, h - padB);
      ctx.stroke();
      ctx.beginPath();
      ctx.arc(px, py, 3.2, 0, Math.PI * 2);
      ctx.fillStyle = stroke;
      ctx.fill();
      ctx.lineWidth = 1.5;
      ctx.strokeStyle = "rgba(10,10,16,0.9)";
      ctx.stroke();
    }
    return geom;
  };

  paint();

  if (tip) {
    canvas.onmousemove = (event) => {
      const box = canvas.getBoundingClientRect();
      const current = geom || { w: box.width, h: box.height };
      const rel = (event.clientX - box.left) / Math.max(1, box.width);
      hover = Math.max(0, Math.min(n - 1, Math.round(rel * (n - 1))));
      paint();
      tip.classList.add("on");
      placeTip(tip, canvas, current.x(hover), current.y(points[hover].value));
      tip.innerHTML = opts.tipHtml ? opts.tipHtml(points[hover]) : points[hover].label;
    };
    canvas.onmouseleave = () => {
      hover = -1;
      tip.classList.remove("on");
      paint();
    };
  }

  drawIn(canvas, paint, (p) => {
    reveal = p;
  });
  autoRedraw(canvas, paint);
}

/** Vertical bars, used for daily volume and the 24h histogram. */
export function barChart(canvas, points, opts = {}) {
  describe(canvas, opts.summary);
  if (!points.length) return;
  const tip = opts.tip;
  const padT = 6;
  const padB = opts.labels ? 15 : 3;
  const n = points.length;
  const values = points.map((p) => p.value);
  const max = Math.max(...values, 1);
  let geom = null;
  let reveal = 1;

  const paint = () => {
    if (!canvas.clientWidth || !canvas.clientHeight) return;
    const { ctx, w, h } = setup(canvas);
    const innerH = h - padT - padB;
    const gap = n > 20 ? 1.2 : 3;
    const bw = Math.max(1.5, (w - gap * (n - 1)) / n);
    const base = h - padB;
    const grow = reveal < 1 ? Math.max(0, reveal) : 1;
    geom = { w, h, gap, bw, base, innerH, ctx };

    points.forEach((point, i) => {
      const bh = point.value > 0 ? Math.max(1.6, (point.value / max) * innerH) * grow : 0;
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
  };

  paint();

  if (tip) {
    canvas.onmousemove = (event) => {
      const box = canvas.getBoundingClientRect();
      const current = geom;
      if (!current) return;
      const rel = (event.clientX - box.left) / Math.max(1, box.width);
      const step = (current.bw + current.gap) / Math.max(1, current.w);
      const index = Math.max(0, Math.min(n - 1, Math.floor(rel / Math.max(1e-6, step))));
      tip.classList.add("on");
      placeTip(
        tip,
        canvas,
        index * (current.bw + current.gap) + current.bw / 2,
        current.base - (values[index] / max) * current.innerH
      );
      tip.innerHTML = opts.tipHtml ? opts.tipHtml(points[index]) : points[index].label;
      if (opts.onHover) opts.onHover(index);
    };
    canvas.onmouseleave = () => {
      tip.classList.remove("on");
      if (opts.onHover) opts.onHover(-1);
    };
  }

  drawIn(canvas, paint, (p) => {
    reveal = p;
  });
  autoRedraw(canvas, paint);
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
