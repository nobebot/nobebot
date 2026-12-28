import { find } from "./dom";
import { hint } from "./hint";
import { settings } from "./own";
import { text } from "./text";

/** Every shortcut with what it does. */
export interface KeyGroup {
  title: string;
  keys: [string, string][];
}

/** Whether this key sends the message. `isList` says that the list of commands is open. */
export function isSending({ key, shiftKey, ctrlKey, metaKey }: KeyboardEvent, isList: boolean): boolean {
  if (key !== "Enter") return false;
  if (ctrlKey || metaKey) return true;
  // In the list, it chooses what the user sees there.
  return !shiftKey && (settings.send_with === "enter" || isList);
}

export function sendKey(): string {
  return settings.send_with === "enter" ? "Enter" : "Ctrl+Enter";
}

/** On the button that does the same. */
export function showSendKey(): void {
  hint(find("send", HTMLButtonElement), `${text.send} (${sendKey()})`);
}

export function shortcuts(): KeyGroup[] {
  const { groups, about } = text.keys;
  const newLine = settings.send_with === "enter" ? "Shift+Enter" : "Enter";
  return [
    {
      title: groups.messages,
      keys: [
        [sendKey(), about.send],
        [newLine, about.newLine],
        ["/", about.commands],
        ["Tab", about.complete],
      ],
    },
    {
      title: groups.tabs,
      keys: [
        ["Ctrl+T", about.addTab],
        ["Ctrl+Tab", about.nextTab],
        ["Ctrl+Shift+Tab", about.previousTab],
        ["F2", about.renameTab],
        ["Delete", about.removeTab],
      ],
    },
    {
      title: groups.board,
      keys: [
        ["← → ↑ ↓", about.nextCard],
        ["Alt+↑ ↓", about.moveCard],
      ],
    },
    {
      title: groups.app,
      keys: [
        ["↑ ↓", about.move],
        ["Esc", about.close],
        ["Ctrl+Q", about.quit],
      ],
    },
  ];
}
