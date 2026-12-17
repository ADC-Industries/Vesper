// The Snapshot menu's rows and what it allows (CantorConsoleB). Pure (unit tested).

/** The recall fade Vesper uses when it keeps none for a snapshot, seconds (`CANTOR_DEFAULT_FADE_S`). */
export const DEFAULT_FADE_S = 0.2;
/** The most snapshots a desk keeps (`CANTOR_MAX_SNAPSHOTS`); saving over one kept is always allowed. */
export const MAX_SNAPSHOTS = 256;
/** The longest new snapshot name, characters (`CANTOR_MAX_SNAPSHOT_NAME`). */
export const MAX_SNAPSHOT_NAME = 64;

export interface SnapshotMenu {
  names: string[];
  rows: { name: string; active: boolean; does: string }[];
  active: { name: string; changed: boolean } | null;
  /** Adding, copying, updating and deleting are the site admins'. */
  admin: boolean;
  adminTip: string;
  /** Adding a new snapshot: an admin's, while the desk keeps fewer than {@link MAX_SNAPSHOTS}. */
  canAdd: boolean;
  addTip: string;
  /** Copy makes the new snapshot from the desk as it is now: only while it is the active one unchanged. */
  canCopy: boolean;
  copyTip: string;
  fadeOf: (name: string) => number | undefined;
}

const fadeText = (s: number) => (s === 0 ? "Recalls at once" : `Recalls over ${Number.isInteger(s) ? s : s.toFixed(1)} s`);

export function snapshotMenu(o: { names: readonly string[]; active: { name: string; changed: boolean } | null; fades: Record<string, number | undefined>; admin: boolean }): SnapshotMenu {
  const names = [...o.names];
  const active = o.active && names.includes(o.active.name) ? o.active : null;
  const fadeOf = (name: string) => o.fades[name];
  const rows = names.map((name) => {
    const isActive = active?.name === name;
    let does = fadeText(fadeOf(name) ?? DEFAULT_FADE_S);
    if (isActive) does += active!.changed ? " · the desk has changed since" : " · the desk is as it holds";
    return { name, active: isActive, does };
  });
  const full = names.length >= MAX_SNAPSHOTS;
  const fullTip = `The desk keeps at most ${MAX_SNAPSHOTS} snapshots: delete one, or update one it keeps`;
  const canCopy = !!active && !active.changed && !full;
  return {
    names,
    rows,
    active,
    admin: o.admin,
    adminTip: "A site admin adds, updates and deletes snapshots",
    canAdd: o.admin && !full,
    addTip: !o.admin ? "A site admin adds, updates and deletes snapshots" : full ? fullTip : "Save the desk as it is now as a new snapshot",
    canCopy,
    copyTip: full ? fullTip : !active ? "No snapshot is active" : active.changed ? `The desk has changed since ${active.name}: Update it first, or Add a new snapshot` : `Make a copy of ${active.name}`,
    fadeOf,
  };
}
