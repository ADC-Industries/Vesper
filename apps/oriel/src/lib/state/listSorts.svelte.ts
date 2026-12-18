// The operator's sort choice for each library list (Svelte 5 runes), remembered on this PC
// only (`creds` preferences, not in the preferences backup and never sent to the server). The
// sorting itself is `listSort.ts`.

import { LIST_KINDS, readSort, sortPrefKey, writeSort, type ListKind, type ListSort } from "../listSort";
import { creds } from "./prefs";

class ListSorts {
  private sorts = $state<Record<ListKind, ListSort>>(Object.fromEntries(LIST_KINDS.map((k) => [k, readSort(k, creds.pref(sortPrefKey(k)))])) as Record<ListKind, ListSort>);

  get(kind: ListKind): ListSort {
    return this.sorts[kind];
  }

  set(kind: ListKind, s: ListSort) {
    this.sorts[kind] = s;
    creds.setPref(sortPrefKey(kind), writeSort(s));
  }
}

export const listSorts = new ListSorts();
