import { aboutPage } from "./about";
import { button, el, find, keepFocus } from "./dom";
import { hint } from "./hint";
import { icon, type IconName } from "./icons";
import { keepLeftNarrow } from "./left";
import { takePlace } from "./own";
import { forgetModels } from "./models";
import { dockPage, generalPage, keysPage, lookPage, newsPage, systemPage, workPage } from "./pages";
import { step } from "./popup";
import { profilePage, showProfileIn } from "./profile";
import { providersPage } from "./providers";
import { shadeEdges } from "./shade";
import { simplify, text } from "./text";

export type PageId = keyof typeof PAGES;

/** In the order of the list, see GROUPS. */
const PAGES = {
  general: ["settings", generalPage],
  look: ["letter", lookPage],
  keys: ["keyboard", keysPage],
  work: ["team", workPage],
  providers: ["plug", providersPage],
  dock: ["dock", dockPage],
  system: ["power", systemPage],
  news: ["bell", newsPage],
  about: ["info", aboutPage],
  // Has the name and the picture of the profile instead.
  profile: [undefined, profilePage],
} as const satisfies Record<string, [IconName | undefined, () => HTMLElement[]]>;
const IDS = Object.keys(PAGES) as PageId[];
/** Which page begins a new part of the list. */
const GROUPS: Partial<Record<PageId, string>> = {
  general: text.settings.groups.app,
  work: text.settings.groups.agents,
  system: text.settings.groups.computer,
};

const opener = find("open-settings", HTMLButtonElement);
/** As big as the window. The conversation stays below it as it is. */
const dialog = find("settings", HTMLDialogElement);
const query = el("input");
query.id = "settings-search";
query.placeholder = text.settings.search;
query.setAttribute("aria-label", text.settings.search);
query.autocomplete = "off";
query.spellcheck = false;
const tabs = IDS.map((id) => {
  const tab = button("", "", () => open(id));
  const [name] = PAGES[id];
  if (name) tab.append(icon(name), el("span", "", text.settings.pages[id]));
  else showProfileIn(tab);
  tab.id = `settings-tab-${id}`;
  tab.setAttribute("role", "tab");
  tab.setAttribute("aria-controls", `settings-${id}`);
  return tab;
});
// The profile stays below the others, also when there is no room for all of them.
const scroller = el(
  "div",
  "",
  ...IDS.slice(0, -1).flatMap((id, index) => {
    const title = GROUPS[id];
    if (!title) return [tabs[index]!];
    const head = el("div", "part", title);
    // Whoever cannot see it gets along without it.
    head.setAttribute("aria-hidden", "true");
    return [head, tabs[index]!];
  }),
);
scroller.setAttribute("role", "presentation");
const list = el("div", "categories", scroller, tabs.at(-1)!);
const sections = IDS.map((id) => {
  const section = el("section");
  section.id = `settings-${id}`;
  section.setAttribute("role", "tabpanel");
  section.setAttribute("aria-labelledby", `settings-tab-${id}`);
  return section;
});
const none = el("p", "quiet", text.settings.nothingFound);
none.setAttribute("role", "status");
const sheet = el("div", "sheet", ...sections, none);
let shown: PageId = "general";

export function setUpSettings(): void {
  const title = el("h2", "", text.tools.settings);
  title.id = "settings-title";
  list.setAttribute("role", "tablist");
  list.setAttribute("aria-orientation", "vertical");
  list.setAttribute("aria-label", text.settings.categories);
  const back = button("", "square back", () => dialog.close());
  back.append(icon("left"));
  back.setAttribute("aria-label", text.settings.back);
  back.setAttribute("aria-keyshortcuts", "Escape");
  const search = el("div", "search", icon("search"), query);
  const head = el("header", "", back, title);
  // Where the buttons of the window are, see title-bar.ts.
  const bar = el("div", "bar");
  for (const part of [head, bar]) part.dataset.bar = "";
  dialog.append(el("div", "side", head, search, list), bar, el("div", "shade", sheet));
  shadeEdges(sheet, ...sections);

  opener.append(icon("settings"));
  opener.setAttribute("aria-label", text.tools.settings);
  hint(opener, text.tools.settings, "right");
  opener.addEventListener("click", () => showSettings());
  keepFocus(opener);
  list.addEventListener("keydown", (event) => {
    const next = step(event.key, tabs.indexOf(document.activeElement as HTMLButtonElement), tabs.length);
    if (next === undefined) return;
    event.preventDefault();
    open(IDS[next]!);
    tabs[next]!.focus();
  });
  query.addEventListener("input", () => {
    filter();
    sheet.scrollTop = 0;
  });
  query.addEventListener("keydown", (event) => {
    if (event.key === "ArrowDown") tabs[IDS.indexOf(shown)]!.focus();
    else if (event.key === "Escape" && query.value) {
      // Only what was searched for, and not the settings as well.
      query.value = "";
      filter();
    } else return;
    event.preventDefault();
  });
  // Some rows come later, or are drawn again.
  new MutationObserver(filter).observe(sheet, { childList: true, subtree: true });
  dialog.addEventListener("close", () => {
    keepLeftNarrow();
    // They may show something that has changed by the next time.
    sections.forEach((section) => section.replaceChildren());
    forgetModels();
  });

  const last = takePlace();
  if (last && last in PAGES) showSettings(last as PageId);
}

export function showSettings(page: PageId = "general"): void {
  if (!dialog.open) {
    query.value = "";
    IDS.forEach((id, index) => {
      sections[index]!.replaceChildren(el("h3", "", text.settings.pages[id]), ...PAGES[id][1]());
    });
    dialog.showModal();
  }
  open(page);
  tabs[IDS.indexOf(page)]!.focus();
}

function open(page: PageId): void {
  shown = page;
  query.value = "";
  filter();
  sheet.scrollTop = 0;
}

/** Shows one page, or what the user is looking for on all of them. */
function filter(): void {
  const words = simplify(query.value).split(/\s+/).filter(Boolean);
  const isSearching = words.length > 0;
  const has = (content: string) => {
    const simple = simplify(content);
    return words.every((word) => simple.includes(word));
  };
  let isEmpty = true;
  IDS.forEach((id, index) => {
    const isShown = !isSearching && id === shown;
    tabs[index]!.setAttribute("aria-selected", String(isShown));
    tabs[index]!.tabIndex = id === shown ? 0 : -1;
    const section = sections[index]!;
    let hasAny = false;
    const page = text.settings.pages[id];
    for (const group of section.querySelectorAll<HTMLElement>(".with-title")) {
      const title = `${page} ${group.querySelector("h4")?.textContent ?? ""}`;
      let isUsed = false;
      for (const row of group.querySelectorAll<HTMLElement>(".group > *")) {
        // The words may be in the title and in the row.
        row.hidden = isSearching && !has(`${title} ${row.textContent}`);
        isUsed ||= !row.hidden;
      }
      group.hidden = !isUsed;
      hasAny ||= isUsed;
    }
    section.hidden = isSearching ? !hasAny : !isShown;
    isEmpty &&= section.hidden;
  });
  none.hidden = !isEmpty;
}
