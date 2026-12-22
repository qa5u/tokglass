// Window backdrop: a plain colour, a still image, an animated GIF or a looping
// video behind the whole app. It sits under everything (sidebar included) and
// costs nothing when the mode is "none".

const root = document.documentElement;
let current = { kind: "none", color: "#0a0a0e", dim: 0.3, file: "", rev: 0 };
let loadedKey = "";

export function backgroundFromSettings(settings = {}) {
  return {
    kind: settings.bg_kind || "none",
    color: /^#[0-9a-f]{6}$/i.test(settings.bg_color || "") ? settings.bg_color : "#0a0a0e",
    dim: Math.min(0.9, Math.max(0, Number(settings.bg_dim ?? 0.3))),
    file: settings.bg_file || "",
    rev: Number(settings.bg_rev) || 0,
  };
}

const reduceMotion = () =>
  document.body.classList.contains("reduce-motion") ||
  (window.matchMedia && matchMedia("(prefers-reduced-motion: reduce)").matches);

function nodes() {
  return {
    image: document.getElementById("bgImage"),
    video: document.getElementById("bgVideo"),
    scrim: document.getElementById("bgScrim"),
    hint: document.getElementById("bgHint"),
  };
}

function clearMedia(image, video) {
  image.classList.remove("on");
  video.classList.remove("on");
  if (image.getAttribute("src")) image.removeAttribute("src");
  if (video.getAttribute("src")) {
    video.pause();
    video.removeAttribute("src");
    video.load();
  }
  loadedKey = "";
}

export function applyBackground(next) {
  current = { ...current, ...(next || {}) };
  const { image, video, scrim, hint } = nodes();
  if (!image || !video || !scrim) return;

  const kind = current.kind === "image" || current.kind === "video" ? current.kind : "none";
  root.dataset.bg = kind;
  root.style.setProperty("--bg-color", current.color || "#0a0a0e");

  const media = kind !== "none" && current.file;
  scrim.style.opacity = media ? String(current.dim) : "0";
  if (hint) {
    hint.textContent = media
      ? `${current.file.replace(/^background\./, "").toUpperCase()} · ${Math.round(
          current.dim * 100
        )}% dim`
      : current.kind === "color"
      ? `Solid ${current.color}`
      : "Plain colour";
  }

  const key = media ? `${kind}:${current.rev}:${current.file}` : "";
  if (key === loadedKey) {
    if (kind === "video") {
      if (loadedKey.startsWith("video:") && !reduceMotion()) video.play().catch(() => {});
      else video.pause();
    }
    return;
  }
  loadedKey = key;

  if (!media) {
    clearMedia(image, video);
    return;
  }

  const src = `/api/v1/background?v=${encodeURIComponent(current.rev)}`;
  if (kind === "image") {
    video.classList.remove("on");
    video.pause();
    image.onload = () => image.classList.add("on");
    image.onerror = () => image.classList.remove("on");
    image.src = src;
    return;
  }

  image.classList.remove("on");
  image.removeAttribute("src");
  video.oncanplay = () => {
    video.classList.add("on");
    if (!reduceMotion()) video.play().catch(() => {});
  };
  video.onerror = () => video.classList.remove("on");
  video.src = src;
  video.load();
}

/** The native shell and the browser both stop the video while hidden. */
export function initBackdrop() {
  const pause = () => {
    const video = document.getElementById("bgVideo");
    if (video) video.pause();
  };
  const resume = () => {
    const video = document.getElementById("bgVideo");
    if (video && current.kind === "video" && video.src && !reduceMotion()) {
      video.play().catch(() => {});
    }
  };
  window.addEventListener("tg-native-hidden", pause);
  window.addEventListener("tg-native-shown", resume);
  document.addEventListener("visibilitychange", () => (document.hidden ? pause() : resume()));
}
