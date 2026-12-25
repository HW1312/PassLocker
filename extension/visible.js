const VISIBLE_BEFORE_CLICK = 250;

let isWatched = false;
let visibleSince;
let shownAt = 0;

export function watchVisibility(element) {
  isWatched = true;
  const watch = new IntersectionObserver(
    ([entry]) => {
      visibleSince = entry.isVisible ? (visibleSince ?? performance.now()) : undefined;
    },
    { threshold: 0.9, trackVisibility: true, delay: 100 },
  );
  watch.observe(element);
  window.addEventListener("resize", () => {
    watch.unobserve(element);
    watch.observe(element);
  });
}

export function markShown() {
  shownAt = performance.now();
}

function isReallyVisible() {
  return !isWatched || performance.now() - Math.max(visibleSince, shownAt) >= VISIBLE_BEFORE_CLICK;
}

export async function staysVisible() {
  while (!isReallyVisible()) {
    if (visibleSince === undefined) return false;
    await new Promise((resolve) => setTimeout(resolve, 20));
  }
  return true;
}
