// Words printed as holes in a plate of ink.
import { table } from "./lists.js";

const still = matchMedia("(prefers-reduced-motion: reduce)");

/** How wide a word is at size 1, so that it can fill its plate. */
const em = (word) => table[word.slice(1)]?.em ?? Math.max(1.2, word.length * 0.46);

const clean = (word) => word.replace(/[&<>"]/g, (c) => `&#${c.charCodeAt(0)};`);
const cut = (side, word) =>
  `<text ${side === "out" ? 'x="100%" text-anchor="end"' : 'x="0"'} y="100%" style="--em:${em(word)}">${clean(word)}</text>`;

let last = 0;
early.ends = (id) => table[id]?.ends;

export function plate(side, word) {
  const id = `w${++last}`;
  const all = 'width="100%" height="100%"';
  return `<svg class="plate plate-${side}" aria-hidden="true"><mask id="${id}" maskUnits="userSpaceOnUse" x="0" y="0" ${all}><rect ${all} fill="#fff"/>${cut(side, word)}</mask><rect ${all} mask="url(#${id})"/></svg>`;
}

/** Change a plate's word: the old one rolls out as the new one rolls in. */
export function roll(svg, word, knock = true) {
  const side = svg.classList.contains("plate-in") ? "in" : "out";
  const mask = svg.querySelector("mask");
  const old = mask.querySelector("text:not(.leaving)");
  if (old.textContent === word) return;
  mask.querySelectorAll(".leaving").forEach((el) => el.remove());
  old.insertAdjacentHTML("afterend", cut(side, word));
  if (still.matches) return old.remove();
  const now = old.nextSibling;
  old.setAttribute("class", "leaving");
  now.setAttribute("class", "arriving");
  setTimeout(() => {
    old.remove();
    now.removeAttribute("class");
  }, 520);
  if (!knock) return;
  svg.classList.remove("struck");
  svg.getBoundingClientRect();
  svg.classList.add("struck");
}
