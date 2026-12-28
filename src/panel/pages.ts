import { invoke } from "@tauri-apps/api/core";
import { accessOf, confirmUnasked, isBlock, limitOf } from "./access";
import { showApprovals } from "./approvals";
import { closedTabs } from "./cast";
import { askToClear } from "./history";
import { el } from "./dom";
import { shortcuts, showSendKey } from "./keys";
import { isPinned, pin } from "./left";
import { choosePlayer, takeModelField } from "./models";
import { comeBack, isCalm, isSystemCalm, prefer, settings, showMotion, showTextSize } from "./own";
import { hint } from "./hint";
import { icon } from "./icons";
import { choice, fact, goOn, group, item, link, remover, row, sign, slider, toggle } from "./rows";
import { showSteps } from "./side";
import { chime } from "./sound";
import { language, text } from "./text";
import type { DockSize, Edge, KnownFolder, Language, Picker, SendKey, TextSize } from "./view";

/** Every language in its own words, so that everybody finds theirs. */
const LANGUAGES: Record<Language, string> = { polish: "Polski", english: "English" };

/** Shows the shortcuts anew, because one of them can be changed. */
let drawShortcuts = (): void => {};

export function generalPage(): HTMLElement[] {
  const { general } = text.settings;
  const languages = choice("language", LANGUAGES, language, async (chosen) => {
    await prefer("language", chosen);
    comeBack("general");
    location.reload();
  });
  const keys = choice<SendKey>("send-with", { enter: "Enter", ctrl_enter: "Ctrl+Enter" }, settings.send_with, (key) => {
    void prefer("send_with", key);
    showSendKey();
    drawShortcuts();
  });
  const restore = toggle("restore-tabs", settings.restore_tabs, (isOn) => void prefer("restore_tabs", isOn));
  const earlier = earlierTabs();
  const clear = link("clear-history", ...general.clear, () =>
    askToClear(() => {
      earlier.forEach((row) => row.remove());
      clear.querySelector("small")!.textContent = text.history.done;
    }), "trash");

  return [
    group("", "", row(languages.button, ...general.language, languages.element)),
    group(
      general.talks,
      "",
      row(keys.button, ...general.sendWith, keys.element),
      row(restore, ...general.restore),
      ...earlier,
      clear,
    ),
  ];
}

/** What was open the last time, and is not now. */
function earlierTabs(): HTMLElement[] {
  const count = closedTabs();
  if (count === 0) return [];
  const open = link("bring-back", text.tabs.closed(count), text.tabs.closedHelp, () => {
    void invoke("bring_back_tabs");
    open.remove();
  }, "undo");
  return [open];
}

/** Where the bots may work, and how. The user adds them above the conversation. The second value draws them again. */
function folders(): [HTMLElement, () => void] {
  const { folders } = text.settings;
  const element = group(folders.title, folders.help, el("p", "setting quiet", folders.none));
  const box = element.querySelector<HTMLElement>(".group")!;
  const problem = el("p", "problem");
  problem.setAttribute("role", "alert");
  element.append(problem);
  const help = element.querySelector(".about")!;
  /** The keyboard goes on where the user has just chosen something. */
  const drawAt = async (id: string) => {
    problem.textContent = "";
    await draw();
    box.querySelector<HTMLElement>(`#${id}`)?.focus();
  };
  const draw = async () => {
    const known = await invoke<KnownFolder[]>("known_folders");
    help.textContent = settings.never_ask && known.length > 0 ? folders.hidden : folders.help;
    const rows = known.map((folder, index) => {
      const { path, name, trusted, exists } = folder;
      const about = isBlock(folder.access) ? folders.removeBlocked : text.known.removeHelp;
      const [remove] = remover(folders.remove, name, about, async () => {
        const isDone = await invoke<boolean>("forget_folder", { path });
        problem.textContent = isDone ? "" : text.known.busy;
        if (!isDone) return;
        await draw();
        goOn(box, index);
      });
      const state = !exists
        ? sign("warning", "", text.known.gone)
        : trusted
          ? sign("trusted", "good", folders.trusted)
          : sign("asks", "warn", folders.asks);
      const id = `folder-access-${index}`;
      const access = accessOf(folder, id, () => void drawAt(id), () => (problem.textContent = text.access.failed));
      const limit = limitOf(folder);
      const line = item(icon("folder"), name, limit || path, remove, state, ...(access ? [access.element] : []));
      hint(line.querySelector<HTMLElement>(".detail")!, limit ? `${path}\n${limit}` : path);
      line.classList.toggle("gone", !exists);
      return line;
    });
    if (rows.length > 0) box.replaceChildren(...rows);
    else box.replaceChildren(el("p", "setting quiet", folders.none));
  };
  void draw();
  return [element, () => void draw()];
}

export function lookPage(): HTMLElement[] {
  const { look } = text.settings;
  const sizes = choice<TextSize>("text-size", look.sizes, settings.text_size, (size) => {
    void prefer("text_size", size);
    showTextSize();
  });
  const calm = toggle("less-motion", settings.less_motion, (isOn) => {
    void prefer("less_motion", isOn);
    showMotion();
    drawBlur();
  });
  const [blur, drawBlur] = blurGroup();
  const [name, help] = look.motion;
  const expanded = toggle("keep-expanded", isPinned(), pin);
  const steps = toggle("show-steps", settings.show_steps, (isOn) => {
    void prefer("show_steps", isOn);
    showSteps();
  });
  return [
    group(
      "",
      "",
      row(sizes.button, ...look.size, sizes.element),
      row(calm, name, isSystemCalm() ? look.systemCalm : help),
      row(expanded, ...look.expanded),
      row(steps, ...look.steps),
    ),
    blur,
  ];
}

/** Motion blur. The second value is for when less motion is chosen. */
function blurGroup(): [HTMLElement, () => void] {
  const { look } = text.settings;
  const isOn = toggle("motion-blur", settings.motion_blur, (isOn) => {
    void prefer("motion_blur", isOn);
    draw();
  });
  const [slide, input] = slider(
    "blur-strength",
    settings.blur_strength,
    (value) => (settings.blur_strength = value),
    (value) => void prefer("blur_strength", value),
  );
  const main = row(isOn, ...look.blur);
  const help = main.querySelector("p")!;
  const draw = () => {
    isOn.disabled = isCalm();
    input.disabled = isCalm() || !settings.motion_blur;
    help.textContent = isCalm() ? look.blurCalm : look.blur[1];
  };
  draw();
  return [group("", "", main, row(input, ...look.blurStrength, slide)), draw];
}

/** What the bots work with, and what they may do. */
export function workPage(): HTMLElement[] {
  const { work } = text.settings;
  const model = takeModelField(work.model, (player) => void prefer("new_bot", player));
  choosePlayer(settings.new_bot);
  const [places, drawPlaces] = folders();
  const neverAsk = toggle("never-ask", settings.never_ask, async (isOn) => {
    // Only when the user has read what that means.
    neverAsk.checked = false;
    if (isOn && !(await confirmUnasked())) return neverAsk.focus();
    neverAsk.checked = isOn;
    await prefer("never_ask", isOn);
    show();
    drawPlaces();
    neverAsk.focus();
  });
  const approvals = link("open-approvals", ...work.approvals, () => void showApprovals());
  const safety = group(work.safety, work.safetyHelp, row(neverAsk, ...work.neverAsk), approvals);
  const show = () => {
    // Nobody would ask without them either.
    approvals.classList.toggle("needless", settings.never_ask);
    safety.querySelector<HTMLElement>(".about")!.hidden = settings.never_ask;
  };
  show();
  return [
    group(work.newBots, work.modelHelp, el("div", "player", model)),
    safety,
    places,
    limits(),
  ];
}

/** What the rules above cannot do. */
function limits(): HTMLElement {
  const { limits } = text.settings;
  const engines = (["opencode", "antigravity", "claude", "codex"] as const).map((engine) => fact(text.engines[engine], limits[engine]));
  return group(limits.title, "", fact(...limits.all), ...engines);
}

/** How the app gets along with the computer. */
export function systemPage(): HTMLElement[] {
  const { system } = text.settings;
  const problem = el("p", "problem");
  problem.setAttribute("role", "alert");
  const start = toggle("autostart", false, async (isOn) => {
    start.disabled = true;
    const isDone = await invoke<boolean>("set_autostart", { isOn });
    start.disabled = false;
    if (!isDone) start.checked = !isOn;
    problem.textContent = isDone ? "" : system.failed;
  });
  // The user can also change it in the system.
  start.disabled = true;
  void invoke<boolean | null>("autostart").then((isOn) => {
    start.checked = isOn === true;
    start.disabled = isOn === null;
  });
  const awake = toggle("keep-awake", settings.keep_awake, (isOn) => void prefer("keep_awake", isOn));
  const asks = toggle("confirm-quit-on", settings.confirm_quit, (isOn) => void prefer("confirm_quit", isOn));
  const pickers = choice<Picker>("picker", system.pickers, settings.picker, (picker) => void prefer("picker", picker));
  const element = group(
    "",
    "",
    row(start, ...system.autostart),
    row(awake, ...system.awake),
    row(asks, ...system.confirm),
    row(pickers.button, ...system.picker, pickers.element),
  );
  element.append(problem);
  return [element];
}

/** The bots on the desktop, see src/dock. */
export function dockPage(): HTMLElement[] {
  const { dock } = text.settings;
  const edges = choice<Edge>("dock-edge", dock.edges, settings.dock_edge, (edge) => void prefer("dock_edge", edge));
  const sizes = choice<DockSize>("dock-size", dock.sizes, settings.dock_size, (size) => void prefer("dock_size", size));
  const hides = toggle("dock-hides", settings.dock_hides, (isOn) => void prefer("dock_hides", isOn));
  const about = group(
    "",
    "",
    row(edges.button, ...dock.edge, edges.element),
    row(sizes.button, ...dock.size, sizes.element),
    row(hides, ...dock.hides),
  );
  about.hidden = !settings.dock;
  const isOn = toggle("dock-on", settings.dock, (isOn) => {
    void prefer("dock", isOn);
    about.hidden = !isOn;
  });
  return [group("", "", row(isOn, ...dock.on)), about];
}

export function newsPage(): HTMLElement[] {
  const { news } = text.settings;
  const kinds = ["question", "permission", "done", "failed"] as const;
  const rows = kinds.map((kind) => {
    const input = toggle(`notify-${kind}`, settings.notify[kind], (isOn) => {
      void prefer("notify", { ...settings.notify, [kind]: isOn });
    });
    return row(input, ...news[kind]);
  });
  const sound = toggle("notify-sound", settings.notify.sound, (isOn) => {
    void prefer("notify", { ...settings.notify, sound: isOn });
    // So that the user knows what to listen for.
    if (isOn) chime();
  });
  return [group("", news.help, ...rows), group("", "", row(sound, ...news.sound))];
}

export function keysPage(): HTMLElement[] {
  const all = el("div", "with-groups");
  drawShortcuts = () => {
    const groups = shortcuts().map(({ title, keys }) =>
      group(title, "", ...keys.map(([key, about]) => fact(about, "", ...drawKeys(key)))),
    );
    all.replaceChildren(...groups);
  };
  drawShortcuts();
  return [all];
}

/** For example Ctrl+T or ↑ ↓. */
export function drawKeys(keys: string): Node[] {
  return keys.split(/[+ ]/).map((key) => el("kbd", "", key));
}
