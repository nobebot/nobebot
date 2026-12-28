/** One commit, as far as the lines between them matter. */
export interface GraphNode {
  id: string;
  parents: string[];
  /** The main branch was here. It goes straight down at the left edge. */
  isMain: boolean;
}

/** Where the lines are at one commit. All numbers are lanes, counted from the left. */
export interface GraphRow {
  lane: number;
  /** They come from above and end here. */
  above: number[];
  /** They pass by. */
  past: number[];
  /** They begin here and go down. */
  below: number[];
}

/**
 * Finds a place for every line. A branch keeps its lane until the commit that it comes from, so
 * that the user can see where that is. Nothing may come before what is based on it.
 */
export function arrange(nodes: GraphNode[]): { rows: GraphRow[]; lanes: number; hasMain: boolean } {
  const hasMain = nodes.some(({ isMain }) => isMain);
  /** The commit that every lane leads to. */
  const lanes: (string | null)[] = hasMain ? [null] : [];
  /** The next commit of the main branch, for each one of them. */
  const next = new Map<string, string>();
  let last: string | undefined;
  for (const { id, isMain, parents } of nodes) {
    if (!isMain) continue;
    if (last !== undefined) next.set(last, id);
    last = id;
    // It goes on below the end of the list.
    if (parents[0] !== undefined) next.set(id, parents[0]);
  }
  const take = (id: string): number => {
    const start = hasMain ? 1 : 0;
    const free = lanes.findIndex((lane, index) => index >= start && lane === null);
    const lane = free < 0 ? lanes.length : free;
    lanes[lane] = id;
    return lane;
  };
  let most = 0;
  const rows = nodes.map(({ id, parents, isMain }) => {
    const above = lanes.flatMap((lane, index) => (lane === id ? [index] : []));
    const lane = isMain ? 0 : (above[0] ?? take(id));
    for (const index of [...above, lane]) lanes[index] = null;
    const past = lanes.flatMap((lane, index) => (lane === null ? [] : [index]));
    const below = parents.map((parent, index) => {
      if (isMain && parent === next.get(id)) {
        lanes[0] = parent;
        return 0;
      }
      if (index === 0 && !isMain) {
        lanes[lane] = parent;
        return lane;
      }
      const known = lanes.indexOf(parent);
      return known < 0 ? take(parent) : known;
    });
    most = Math.max(most, lane + 1, lanes.length);
    while (lanes.length > (hasMain ? 1 : 0) && lanes.at(-1) === null) lanes.pop();
    return { lane, above, past, below: [...new Set(below)] };
  });
  return { rows, lanes: most, hasMain };
}
