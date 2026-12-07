// Unsaved changes (Svelte 5 runes): the forms with a draft (Library ▸ Rundowns' editor, the scene
// editor, Config ▸ Output, Recording and Captions) register a guard while shown; whatever would
// take them away (another page, Library tab, rundown, scene or Config section, disconnecting)
// goes through `unsaved.leave(go)`, which runs `go` at once when nothing is unsaved, else asks
// first (UnsavedDialog: Save / Discard / Cancel). Closing or reloading the window while
// something is unsaved asks the browser's own question.

export interface Guard {
  /** What has the changes, for "Your changes to … aren't saved yet": "the rundown “Sunday”". */
  what: () => string;
  dirty: () => boolean;
  /** Saves; true when it went through (a form error stays on the form, and nothing moves). */
  save: () => Promise<boolean>;
  /** Drops the changes. */
  discard: () => void;
}

export class Unsaved {
  private guards: Guard[] = [];
  /** The question shown: the guard with changes and where to go after. */
  asking = $state.raw<{ guard: Guard; go: () => void } | null>(null);
  saving = $state(false);

  /** Adds a guard; the returned function removes it (an `$effect`'s cleanup). */
  register(g: Guard): () => void {
    this.guards.push(g);
    return () => {
      this.guards = this.guards.filter((x) => x !== g);
      if (this.asking?.guard === g) this.asking = null;
    };
  }

  /** The first guard with changes, if any. */
  get pending(): Guard | null {
    return this.guards.find((g) => g.dirty()) ?? null;
  }

  /** Runs `go` now when nothing is unsaved, else asks first. */
  leave(go: () => void): void {
    const g = this.pending;
    if (!g) return go();
    this.asking = { guard: g, go };
  }

  /** Save: saves, then goes on (asking again if another form has changes); a failed save stays. */
  async save(): Promise<void> {
    const a = this.asking;
    if (!a || this.saving) return;
    this.saving = true;
    let ok = false;
    try {
      ok = await a.guard.save();
    } catch {
      ok = false;
    } finally {
      this.saving = false;
    }
    if (this.asking !== a) return;
    this.asking = null;
    if (ok) this.leave(a.go);
  }

  /** Discard: drops the changes and goes on. */
  discard(): void {
    const a = this.asking;
    if (!a) return;
    this.asking = null;
    a.guard.discard();
    this.leave(a.go);
  }

  /** Cancel: stays. */
  cancel(): void {
    this.asking = null;
  }
}

export const unsaved = new Unsaved();

if (typeof window !== "undefined") {
  window.addEventListener("beforeunload", (e) => {
    if (unsaved.pending) e.preventDefault();
  });
}
