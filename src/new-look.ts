import type { COLORS, Look } from "../assets/shapes";

/** Everything that there is to choose from, with the colors as in the artwork. */
interface Choice {
  shapes: readonly Look["shape"][];
  colors: Readonly<Record<keyof typeof COLORS, string>>;
}

/** In the dock, all agents outside of the panel look like this. */
export const GUEST_LOOK: Look = { shape: "circle", color: "gray" };
/** So many bots before a new one are close to it, and need another color most. */
const NEAR = 8;

/**
 * What a new bot looks like, so that nobody takes it for one of the others. As long as
 * there are colors that nobody has, it gets one of them, and the same goes for shapes.
 * After that, no color comes twice with the same shape, until all of these are taken.
 */
export function newLook(others: readonly Look[], { shapes, colors }: Choice): Look {
  const all = [GUEST_LOOK, ...others];
  const near = others.slice(-NEAR).map(({ color }) => colors[color]);
  const looks = (Object.keys(colors) as Look["color"][]).flatMap((color) => {
    const uses = all.filter((look) => look.color === color);
    const nearest = Math.min(...near.map((other) => distance(colors[color], other)));
    return shapes.map((shape) => ({
      look: { shape, color },
      // From the most to the least important. Smaller is better.
      rank: [
        uses.filter((look) => look.shape === shape).length,
        uses.length,
        all.filter((look) => look.shape === shape).length,
        -nearest,
      ],
    }));
  });
  const best = looks.reduce((best, next) => (isBetter(next.rank, best.rank) ? next : best));
  return best.look;
}

function isBetter(rank: number[], than: number[]): boolean {
  const index = rank.findIndex((value, index) => value !== than[index]);
  return index >= 0 && rank[index]! < than[index]!;
}

/** How different two colors look, roughly. */
function distance(one: string, other: string): number {
  const [a, b] = [one, other].map((color) => [1, 3, 5].map((at) => parseInt(color.slice(at, at + 2), 16)));
  const [red, green, blue] = a!.map((value, index) => value - b![index]!) as [number, number, number];
  return Math.hypot(1.4 * red, 2 * green, 1.6 * blue);
}
