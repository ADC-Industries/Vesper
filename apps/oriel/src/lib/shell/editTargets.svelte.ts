// The Edit menu's Cut / Copy / Paste / Duplicate / Delete / Select All and their keys, acting
// on the focused view (plan 3.2: "editors and lists"). A view that can edit registers an
// `EditTarget` on its root element (`{@attach editTarget(…)}`); the last view the pointer or
// the focus went into is the focused one. Clicks in the header, menus and dialogs
// (`[data-edit-neutral]`) leave it as it was, so the Oriel menu acts on the view that was in use.
// A text field keeps its own keys; from the menu it gets the browser's own cut / copy / paste /
// select all. A view that is "always there" while open (the slide editor's canvas) registers as
// a fallback: it gets the commands when no other view has the focus.
//
// One dispatcher (MainView's keydown → `editKey`) runs the keys: no view handles these keys
// itself, so nothing runs twice.

import { untrack } from "svelte";
import { isTyping } from "./keyboard";

export type EditCommand = "cut" | "copy" | "paste" | "duplicate" | "delete" | "selectAll";

export const EDIT_COMMANDS: EditCommand[] = ["cut", "copy", "paste", "duplicate", "delete", "selectAll"];

/** The keys, as the menu shows them (the shortcut table's "editors and lists" rows). */
export const EDIT_KEYS: Record<EditCommand, string> = {
  cut: "Ctrl+X",
  copy: "Ctrl+C",
  paste: "Ctrl+V",
  duplicate: "Ctrl+D",
  delete: "Delete",
  selectAll: "Ctrl+A",
};

/** What a view does with the commands. `can` decides the menu's enabled state (reactive). */
export interface EditTarget {
  /** A short name of what it edits ("slides", "playlist items"): menu titles and tests. */
  name: string;
  can(cmd: EditCommand): boolean;
  run(cmd: EditCommand): void | Promise<void>;
}

interface Reg {
  root: Element;
  target: EditTarget;
  fallback: boolean;
}

/** Minimal key event shape (testable without a DOM). */
export interface EditKeyLike {
  key: string;
  code: string;
  ctrlKey: boolean;
  metaKey: boolean;
  altKey: boolean;
  shiftKey: boolean;
}

/** The edit command a key press means, or null. Ctrl+Alt (AltGr) and Shift combinations are
 *  never commands; Delete (or Backspace) is the plain key. */
export function editCommandForKey(e: EditKeyLike): EditCommand | null {
  const mod = e.ctrlKey || e.metaKey;
  if (e.altKey || e.shiftKey) return null;
  if (!mod) return e.key === "Delete" || e.key === "Backspace" ? "delete" : null;
  switch (e.code) {
    case "KeyX":
      return "cut";
    case "KeyC":
      return "copy";
    case "KeyV":
      return "paste";
    case "KeyD":
      return "duplicate";
    case "KeyA":
      return "selectAll";
  }
  return null;
}

/** The registration an element belongs to: the innermost registered root holding it. */
export function regFor<R extends { root: { contains(n: unknown): boolean } }>(regs: readonly R[], el: unknown): R | null {
  let best: R | null = null;
  for (const r of regs) if (r.root.contains(el) && (!best || best.root.contains(r.root))) best = r;
  return best;
}

class EditTargets {
  #regs: Reg[] = [];
  // Raw state: a registration must stay the object `register` keeps (a deep proxy of it would
  // never be found again).
  /** The focused view's registration (pointer or focus went into it last). */
  #active = $state.raw<Reg | null>(null);
  /** A text field that had the focus last (the menu's commands act on it natively). */
  #field = $state.raw<HTMLElement | null>(null);
  /** Bumped when a registration comes or goes, and when the menu opens (the menu re-derives:
   * a text field's selection is no signal). */
  #version = $state(0);
  /** The last pointer press was in a neutral place (header, menu, dialog). */
  #neutralPress = false;
  #installed = false;

  /** Starts following pointer and focus (once, from the main view). */
  install(): () => void {
    if (this.#installed || typeof window === "undefined") return () => {};
    this.#installed = true;
    // After the event, never in it: the browser sends focus events in the middle of Svelte's
    // own DOM updates (a dialog's focused field removed sends `focusout`, an element added
    // with autofocus `focusin`), where writing state is `state_unsafe_mutation`. In order.
    const on = (e: Event) => {
      const press = e.type === "pointerdown";
      queueMicrotask(() => this.note(e.target, press));
    };
    const out = (e: FocusEvent) => {
      const next = e.relatedTarget;
      queueMicrotask(() => this.left(e.target, next));
    };
    window.addEventListener("pointerdown", on, true);
    window.addEventListener("focusin", on, true);
    window.addEventListener("focusout", out, true);
    return () => {
      this.#installed = false;
      window.removeEventListener("pointerdown", on, true);
      window.removeEventListener("focusin", on, true);
      window.removeEventListener("focusout", out, true);
    };
  }

  /** Records where the pointer (`press`) or focus went. */
  note(target: EventTarget | null, press = false) {
    const el = target as Element | null;
    if (!el || typeof (el as Element).closest !== "function") return;
    if (press || isTyping(el)) this.#neutralPress = false;
    if (isTyping(el)) {
      this.#field = el as HTMLElement;
      this.#active = null;
      return;
    }
    if (el.closest("[data-edit-neutral], [role=menu], [role=dialog], [aria-modal=true]")) {
      if (press) this.#neutralPress = true;
      return;
    }
    this.#field = null;
    this.#active = regFor(this.#regs, el);
  }

  /**
   * Focus left `target` for `next` (null: for nothing, as a field's Escape blurs it). A text
   * field left for nothing no longer has the commands: the view it is in gets them (else the
   * fallback), unless a press in the header or a menu took the focus (the menu acts on the
   * field). Focus going to another element is noted by its focusin.
   */
  left(target: EventTarget | null, next: EventTarget | null) {
    if (next || this.#neutralPress || !target || target !== this.#field) return;
    this.#field = null;
    this.#active = regFor(this.#regs, target);
  }

  /** The menu is opening: re-read what the commands can do (a text field's selection). */
  refresh() {
    this.#version++;
  }

  register(root: Element, target: EditTarget, fallback = false): () => void {
    const reg: Reg = { root, target, fallback };
    this.#regs.push(reg);
    this.#version++;
    return () => {
      this.#regs = this.#regs.filter((r) => r !== reg);
      if (this.#active === reg) this.#active = null;
      this.#version++;
    };
  }

  /** The view the commands go to now (null: none, or a text field has them). */
  get current(): EditTarget | null {
    void this.#version;
    if (this.#field?.isConnected) return null;
    const a = this.#active;
    if (a && a.root.isConnected && this.#regs.includes(a)) return a.target;
    const fb = [...this.#regs].reverse().find((r) => r.fallback && r.root.isConnected);
    return fb?.target ?? null;
  }

  /** The text field the menu's commands act on, if one had the focus last. */
  get field(): HTMLElement | null {
    void this.#version;
    return this.#field?.isConnected ? this.#field : null;
  }

  /** Whether the Edit menu's command is enabled. */
  can(cmd: EditCommand): boolean {
    if (this.field) return fieldCan(this.field, cmd);
    return this.current?.can(cmd) ?? false;
  }

  /** Runs a command from the menu. */
  run(cmd: EditCommand): void {
    const f = this.field;
    if (f) return void fieldRun(f, cmd);
    const t = this.current;
    if (t?.can(cmd)) void t.run(cmd);
  }

  /**
   * A key press: runs the command when the focused view takes it (and prevents the browser's
   * default), else leaves the key alone. A text field keeps its keys.
   */
  key(e: KeyboardEvent): boolean {
    const cmd = editCommandForKey(e);
    if (!cmd || e.defaultPrevented || isTyping(e.target)) return false;
    const t = this.current;
    if (!t?.can(cmd)) return false;
    e.preventDefault();
    void t.run(cmd);
    return true;
  }
}

export const editTargets = new EditTargets();

/** Svelte attachment: `<div {@attach editTarget(target)}>`. */
export function editTarget(target: EditTarget, opts: { fallback?: boolean } = {}) {
  return (node: Element) => untrack(() => editTargets.register(node, target, !!opts.fallback));
}

// ---------------------------------------------------------------- text fields (native)

type Field = HTMLInputElement | HTMLTextAreaElement | HTMLElement;

/** An `<input>` or `<textarea>` (by tag: works without a DOM's classes in tests). */
function inputLike(f: Field): f is HTMLInputElement | HTMLTextAreaElement {
  return f.tagName === "INPUT" || f.tagName === "TEXTAREA";
}

function selection(f: Field): string {
  if (inputLike(f)) {
    try {
      return f.value.slice(f.selectionStart ?? 0, f.selectionEnd ?? 0);
    } catch {
      return "";
    }
  }
  return typeof window !== "undefined" ? (window.getSelection()?.toString() ?? "") : "";
}

function readOnly(f: Field): boolean {
  return inputLike(f) && (f.readOnly || f.disabled);
}

function fieldCan(f: Field, cmd: EditCommand): boolean {
  switch (cmd) {
    case "copy":
      return selection(f) !== "";
    case "cut":
      return selection(f) !== "" && !readOnly(f);
    case "paste":
      return !readOnly(f);
    case "selectAll":
      return true;
    case "duplicate":
    case "delete":
      return false;
  }
}

async function fieldRun(f: Field, cmd: EditCommand): Promise<void> {
  f.focus();
  switch (cmd) {
    case "selectAll":
      if (inputLike(f)) f.select();
      else document.execCommand("selectAll");
      return;
    case "cut":
    case "copy":
      document.execCommand(cmd);
      return;
    case "paste": {
      // Browsers refuse execCommand("paste"); the async clipboard asks for permission.
      let text: string | null = null;
      try {
        text = await navigator.clipboard.readText();
      } catch {
        text = null;
      }
      f.focus();
      if (text !== null) document.execCommand("insertText", false, text);
      return;
    }
  }
}
