window.afterpieceReady = true;

// Show the latest release tag next to the download button.
fetch("https://api.github.com/repos/totovskimartin/afterpiece/releases/latest")
  .then((response) => (response.ok ? response.json() : null))
  .then((release) => {
    if (release && release.tag_name) {
      document.getElementById("release").textContent = release.tag_name;
    }
  })
  .catch(() => {});

const reduceMotion = window.matchMedia("(prefers-reduced-motion: reduce)");

// ---------- Scroll reveal ----------

const revealer = new IntersectionObserver(
  (entries) => {
    for (const entry of entries) {
      if (entry.isIntersecting) {
        entry.target.classList.add("in");
        revealer.unobserve(entry.target);
      }
    }
  },
  { threshold: 0.15 },
);
document.querySelectorAll(".reveal").forEach((el) => revealer.observe(el));

// ---------- The app mockup ----------

const DESIGN_WIDTH = 1199;
const demo = document.getElementById("demo");
const frame = demo.parentElement;

function fit() {
  demo.style.setProperty("--s", String(frame.clientWidth / DESIGN_WIDTH));
}
new ResizeObserver(fit).observe(frame);
fit();

const today = document.getElementById("today");
const template = document.getElementById("new-clip");
const toast = demo.querySelector(".app-toast");
const key = demo.querySelector(".app-key");
const cursor = demo.querySelector(".app-cursor");
const counts = demo.querySelectorAll("[data-count]");

const wait = (ms) => new Promise((resolve) => setTimeout(resolve, ms));
const ease = "cubic-bezier(0.2, 0.7, 0.2, 1)";

function scale() {
  return demo.getBoundingClientRect().width / DESIGN_WIDTH;
}

// Where an element sits inside the mockup, in design pixels.
function spot(el) {
  const d = demo.getBoundingClientRect();
  const r = el.getBoundingClientRect();
  const s = d.width / DESIGN_WIDTH;
  return { x: (r.left - d.left) / s, y: (r.top - d.top) / s, w: r.width / s, h: r.height / s };
}

// Animate cards to their new places after a DOM change (FLIP).
function flip(change) {
  const items = [...demo.querySelectorAll("[data-clip], [data-flip]")];
  const before = new Map(items.map((el) => [el, el.getBoundingClientRect()]));
  change();
  const s = scale();
  for (const [el, was] of before) {
    if (!el.isConnected) continue;
    const now = el.getBoundingClientRect();
    const dx = (was.left - now.left) / s;
    const dy = (was.top - now.top) / s;
    if (Math.abs(dx) < 0.5 && Math.abs(dy) < 0.5) continue;
    el.animate([{ transform: `translate(${dx}px, ${dy}px)` }, { transform: "none" }], {
      duration: 650,
      easing: ease,
    });
  }
}

let at = { x: 1080, y: 560 };
function moveCursor(x, y, duration) {
  const from = `translate(${at.x}px, ${at.y}px)`;
  at = { x, y };
  return cursor
    .animate([{ transform: from }, { transform: `translate(${x}px, ${y}px)` }], {
      duration,
      easing: "cubic-bezier(0.45, 0.05, 0.25, 1)",
      fill: "forwards",
    })
    .finished;
}

function setCount(n) {
  counts.forEach((el) => (el.textContent = String(n)));
}

let visible = false;
new IntersectionObserver(
  ([entry]) => {
    visible = entry.isIntersecting;
  },
  { threshold: 0.35 },
).observe(frame);

async function untilWatched() {
  while (!visible || document.hidden) await wait(300);
}

async function cycle() {
  await untilWatched();

  // 1. The player hits F8 in game.
  key.classList.add("show");
  await wait(450);
  key.classList.add("press");
  await wait(180);
  key.classList.remove("press");
  await wait(220);

  // 2. The clip is saved and lands at the top of Today.
  toast.classList.add("show");
  const card = template.content.firstElementChild.cloneNode(true);
  flip(() => today.prepend(card));
  card.animate(
    [
      { opacity: 0, transform: "scale(0.9)" },
      { opacity: 1, transform: "none" },
    ],
    { duration: 500, easing: ease },
  );
  setCount(6);
  await wait(700);
  key.classList.remove("show");
  await wait(500);

  // 3. The cursor goes to it, and it previews on hover.
  const target = spot(card.querySelector(".clip-thumb"));
  await moveCursor(target.x + target.w * 0.55, target.y + target.h * 0.5, 1000);
  card.classList.add("is-hover");
  await wait(200);

  // The hover preview plays the real clip once, start to end.
  const video = card.querySelector("video");
  video.currentTime = 0;
  const length = Number.isFinite(video.duration) ? video.duration : 3.6;
  card.style.setProperty("--preview", `${length}s`);
  card.classList.add("is-playing");
  video.play().catch(() => {});
  await wait(1100);
  toast.classList.remove("show");
  await wait(length * 1000 - 1100);
  video.pause();
  await wait(300);

  // 4. Move away, then put the library back for the next loop.
  card.classList.remove("is-hover", "is-playing");
  await moveCursor(1080, 560, 900);
  await wait(1100);
  await card.animate([{ opacity: 1 }, { opacity: 0, transform: "scale(0.96)" }], {
    duration: 350,
    easing: "ease",
    fill: "forwards",
  }).finished;
  flip(() => card.remove());
  setCount(5);
  await wait(1700);
}

async function play() {
  await untilWatched();
  await wait(900); // let the scroll reveal settle first
  cursor.style.transform = `translate(${at.x}px, ${at.y}px)`;
  cursor.animate([{ opacity: 0 }, { opacity: 1 }], { duration: 400, fill: "forwards" });
  await wait(600);
  for (;;) await cycle();
}

if (!reduceMotion.matches) play();
