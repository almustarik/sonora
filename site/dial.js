// Moves the needle along the dial as the page scrolls. Without this, the dial is a plain menu.
const scale = document.querySelector(".scale");
const needle = scale.querySelector(".needle");
const links = [...scale.querySelectorAll("a")];
const stations = [...document.querySelectorAll("[data-station]")];
document.documentElement.classList.add("js");

function tune() {
  const at = scrollY + innerHeight * 0.4;
  const end = document.documentElement.scrollHeight - innerHeight;
  // The needle sits on a name when that section reaches reading height.
  const stops = [
    [innerHeight * 0.4, 0],
    ...stations.map((s, i) => [s.offsetTop + innerHeight * 0.3, (i + 0.5) / stations.length]),
  ];
  let place = stops.at(-1)[1];
  for (let i = 1; i < stops.length; i++) {
    const [from, a] = stops[i - 1];
    const [to, b] = stops[i];
    if (at < to) {
      place = a + (b - a) * Math.max(0, (at - from) / (to - from));
      break;
    }
  }
  if (end - scrollY < 2) place = stops.at(-1)[1];
  needle.style.left = `${place * 100}%`;
  const near = Math.round(place * links.length - 0.5);
  links.forEach((link, i) => {
    if (i === near && place > 0.05) link.setAttribute("aria-current", "true");
    else link.removeAttribute("aria-current");
  });
}

let waiting = false;
const soon = () => {
  if (waiting) return;
  waiting = true;
  requestAnimationFrame(() => {
    waiting = false;
    tune();
  });
};
addEventListener("scroll", soon, { passive: true });
addEventListener("resize", soon);
addEventListener("load", tune);
tune();
