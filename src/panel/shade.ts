/**
 * Lets what scrolls in `field` fade out at the upper and at the lower edge, as long as there
 * is more of it in that direction. `contents` is what may grow without a scroll. The result
 * looks again, for changes that nothing else tells.
 *
 * The shades belong to the box around the field and not to what scrolls, so nothing has to
 * be drawn again. The box is `.shade` in the style sheet, with the color of what is behind.
 */
export function shadeEdges(field: HTMLElement, ...contents: Element[]): () => void {
  const box = field.parentElement!;
  const show = () => {
    const { scrollTop, scrollHeight, clientHeight } = field;
    // The empty space at the ends is not worth a hint.
    const { paddingTop, paddingBottom } = getComputedStyle(field);
    box.classList.toggle("more-above", scrollTop > parseFloat(paddingTop) + 1);
    box.classList.toggle("more-below", scrollHeight - clientHeight - scrollTop > parseFloat(paddingBottom) + 1);
  };
  field.addEventListener("scroll", show, { passive: true });
  const watcher = new ResizeObserver(show);
  for (const element of [field, ...contents]) watcher.observe(element);
  show();
  return show;
}

/** Must match `scroll-padding` of the message in the style sheet. That does the same for the keyboard. */
const CLEAR = 22;

/** After a click into a line below a shade, moves it out of there, so that the cursor can be seen. */
export function keepClear(field: HTMLTextAreaElement): void {
  field.addEventListener("click", ({ clientY }) => {
    // Whoever has marked something wants to see that, and not one end of it.
    if (field.selectionStart !== field.selectionEnd) return;
    const { top, bottom } = field.getBoundingClientRect();
    if (clientY < top + CLEAR) field.scrollTop -= CLEAR;
    else if (clientY > bottom - CLEAR) field.scrollTop += CLEAR;
  });
}
