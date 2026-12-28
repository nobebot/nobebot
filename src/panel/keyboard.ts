const MOVES = ["Tab", "ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Home", "End"];

/**
 * Tells the style sheet with `.keys` whether the user moves with the keyboard.
 * Browsers also draw a ring around a text field after a click, and around what
 * gets the focus after one, such as the first button of a dialog.
 */
export function followKeyboard(): void {
  const { classList } = document.documentElement;
  // First of all, so that whoever moves the focus does it with the ring.
  window.addEventListener(
    "keydown",
    ({ key, target }) => {
      const isWriting = target instanceof Element && target.matches("textarea, input:not([type])");
      if (key === "Tab" || (MOVES.includes(key) && !isWriting)) classList.add("keys");
    },
    true,
  );
  window.addEventListener(
    "pointerdown",
    ({ pointerType }) => {
      classList.remove("keys");
      // A finger cannot point at a row to see what can be done with it.
      classList.toggle("touch", pointerType === "touch");
    },
    true,
  );
}
