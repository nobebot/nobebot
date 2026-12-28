import { invoke } from "@tauri-apps/api/core";
import type { Look } from "../../assets/shapes";
import { followBusy, isAnybodyBusy } from "./cast";
import { guard, leave, unsaved } from "./closing";
import { button, el, find, keepFocus } from "./dom";
import { pickPicture } from "./picker";
import { hint } from "./hint";
import { icon } from "./icons";
import { colors, LookField, shapes } from "./look";
import { comeBack, forgetProfile, settings } from "./own";
import { dropPicture, face, LiveFace, usePicture } from "./picture";
import { group, item, link, tool } from "./rows";
import { drawStats } from "./stats";
import { text } from "./text";
import type { FolderProblem, Profile, ProfileProblem } from "./view";

const opener = find("profile", HTMLButtonElement);
/** What shows whose conversations these are, and leads to the page of the profile. */
const places: HTMLButtonElement[] = [];
/** On the bar on the left, and on the page of the profile. */
const [small, big] = [new LiveFace(), new LiveFace(true)];
const dialog = find("profile-dialog", HTMLDialogElement);

/** Must match `MAX_NAME` in src-tauri/src/team.rs. */
const MAX_NAME = 32;

/** `open` shows the settings of the profile. */
export function setUpProfile(open: () => void): void {
  opener.addEventListener("click", open);
  keepFocus(opener);
  showProfileIn(opener);
}

export function showProfileIn(place: HTMLButtonElement): void {
  places.push(place);
  showProfile();
}

function nameOf({ name }: Profile): string {
  return name || text.profile.first;
}

function showProfile(): void {
  const { profile } = settings;
  for (const place of places) {
    const label = text.profile.current(nameOf(profile));
    place.replaceChildren(place === opener ? small.show(profile) : face(profile));
    if (place === opener) {
      // There is only room for the picture.
      place.setAttribute("aria-label", label);
      hint(place, label, "right");
    } else {
      place.append(el("span", "", nameOf(profile)));
      hint(place, label);
    }
  }
}

export function profilePage(): HTMLElement[] {
  const others = group(text.profile.all, text.profile.allHelp);
  const all = others.querySelector<HTMLElement>(".group")!;
  const redraw = () => {
    showProfile();
    void drawProfiles(all, add);
  };
  const add = link("add-profile", text.profile.new, text.profile.newHelp, () => askForNew(redraw), "plus");
  const stats = el("div", "with-groups");
  void drawStats().then((drawn) => stats.replaceChildren(...drawn));
  return [drawOwn(redraw), others, drawShared(), stats];
}

/** The name and the look of the current one. */
function drawOwn(redraw: () => void): HTMLElement {
  const picture = el("div", "own-face");
  const name = el("input");
  name.id = "profile-name";
  name.maxLength = MAX_NAME;
  name.value = settings.profile.name;
  name.placeholder = text.profile.first;
  const problem = el("p", "problem");
  problem.setAttribute("role", "alert");
  const look = new LookField("profile", () => save());
  look.value = settings.profile;
  const drop = tool("trash", text.profile.drop, async () => {
    await dropPicture(settings.profile.id);
    settings.profile.has_picture = false;
    draw();
    choose.focus();
  });
  const choose = tool("picture", `${text.profile.picture}: ${text.profile.choose}`, async () => {
    const path = await pickPicture();
    if (!path) return;
    problem.textContent = "";
    try {
      await usePicture(path, settings.profile.id);
      settings.profile.has_picture = true;
    } catch (error) {
      problem.textContent = text.folders.problems[error as FolderProblem] ?? text.folders.problems.bad_picture;
    }
    draw();
  }, `${text.profile.picture}\n${text.profile.pictureHelp}`);
  choose.id = "choose-picture";

  // Nobody would see a change of it now.
  const avatarHelp = el("p", "", text.profile.avatarHelp);
  const draw = () => {
    avatarHelp.hidden = !settings.profile.has_picture;
    picture.replaceChildren(big.show(settings.profile));
    drop.hidden = !settings.profile.has_picture;
    redraw();
  };
  const save = () => {
    settings.profile = { ...settings.profile, ...look.value, name: name.value.trim() };
    void invoke<Profile>("change_profile", { name: name.value, look: look.value }).then((saved) => {
      // Not everything can be in a name.
      settings.profile = saved;
      draw();
    });
    draw();
  };
  name.addEventListener("input", save);
  name.addEventListener("change", () => (name.value = settings.profile.name));

  const label = el("label", "", text.profile.name);
  label.htmlFor = name.id;
  const own = group(
    text.profile.this,
    "",
    el("div", "setting me", picture, el("div", "field", label, name, problem), el("div", "actions", choose, drop)),
    el("div", "setting looks", look.element, avatarHelp),
  );
  draw();
  return own;
}

/** Below the profiles is the way to a new one. */
async function drawProfiles(box: HTMLElement, add: HTMLElement): Promise<void> {
  const profiles = await invoke<Profile[]>("profiles");
  const redraw = () => void drawProfiles(box, add);
  const problem = el("p", "problem");
  problem.setAttribute("role", "alert");
  const switches: HTMLButtonElement[] = [];
  const rows = profiles.map((profile) => {
    const name = nameOf(profile);
    if (profile.is_current) return item(face(profile), name, "", el("span", "tag", text.profile.used));
    // So much is lost with it that it has a window of its own to ask.
    const remove = tool("trash", `${text.profile.remove}: ${name}`, () => askToRemove(profile, redraw), text.profile.remove);
    remove.classList.add("remove");
    const open = tool("switch", `${text.profile.switch}: ${name}`, () => void switchTo(profile, problem), text.profile.switch);
    switches.push(open);
    return item(face(profile), name, "", remove, open);
  });
  box.replaceChildren(...rows, add, problem);
  // The app checks it as well, but the user should know before.
  followBusy(box, () => {
    const isBusy = isAnybodyBusy();
    for (const open of switches) open.disabled = isBusy;
    const why = isBusy && switches.length > 0 ? text.profile.problems.busy : "";
    if (problem.textContent !== why) problem.textContent = why;
  });
}

async function switchTo({ id }: Profile, problem: HTMLElement): Promise<void> {
  try {
    await invoke("switch_profile", { id });
  } catch (error) {
    problem.textContent = text.profile.problems[error as ProfileProblem] ?? text.profile.problems.failed;
    return;
  }
  comeBack("profile");
  // Everything here is about the other one.
  location.reload();
}

/** So that nobody has to guess what the others will see. */
function drawShared(): HTMLElement {
  const lines = text.profile.shared.map(([name, about]) => el("p", "", el("b", "", `${name}: `), about));
  return group(text.profile.sharedTitle, "", el("div", "setting stacked", ...lines));
}

function show(iconName: "person" | "warning", question: string, ...content: HTMLElement[]): void {
  const title = el("h2", "", icon(iconName), question);
  title.id = "profile-dialog-title";
  dialog.replaceChildren(title, ...content);
  dialog.showModal();
}

function askForNew(redraw: () => void): void {
  const any = <T>(list: readonly T[]) => list[Math.floor(Math.random() * list.length)]!;
  const look = new LookField("new-profile", () => {});
  look.value = { shape: any(shapes), color: any(colors) } satisfies Look;
  const name = el("input");
  name.id = "new-profile-name";
  name.maxLength = MAX_NAME;
  const label = el("label", "", text.profile.name);
  label.htmlFor = name.id;
  const problem = el("p", "problem");
  problem.setAttribute("role", "alert");
  name.addEventListener("input", () => (problem.textContent = ""));
  const cancel = button(text.cancel, "", () => leave(dialog));
  const buttons = el("div", "buttons", el("button", "primary", text.profile.create), cancel);
  const form = el("form", "", el("div", "field", label, name), problem, look.element, buttons);
  form.addEventListener("submit", (event) => {
    event.preventDefault();
    if (!name.value.trim()) {
      problem.textContent = text.profile.nameMissing;
      return name.focus();
    }
    invoke<Profile>("create_profile", { name: name.value, look: look.value }).then(
      () => {
        dialog.close();
        redraw();
      },
      (error: unknown) => {
        problem.textContent = text.profile.problems[error as ProfileProblem] ?? text.profile.problems.failed;
      },
    );
  });
  guard(dialog, () => unsaved(name.value.trim() !== ""));
  show("person", text.profile.new, el("p", "", text.profile.createHelp), form);
  name.focus();
}

function askToRemove(profile: Profile, redraw: () => void): void {
  guard(dialog);
  const problem = el("p", "problem");
  problem.setAttribute("role", "alert");
  const keep = button(text.cancel, "primary", () => dialog.close());
  const remove = button(text.profile.remove, "danger", () => {
    remove.disabled = true;
    const done = () => {
      forgetProfile(profile);
      redraw();
    };
    invoke("remove_profile", { id: profile.id }).then(
      () => {
        done();
        dialog.close();
      },
      (error: unknown) => {
        problem.textContent = text.profile.problems[error as ProfileProblem] ?? text.profile.problems.failed;
        done();
      },
    );
  });
  show(
    "warning",
    text.profile.removeTitle(nameOf(profile)),
    el("p", "", text.profile.removeHelp),
    el("p", "", text.profile.forgets),
    el("p", "", text.tabs.keeps),
    problem,
    el("div", "buttons", keep, remove),
  );
  keep.focus();
}
