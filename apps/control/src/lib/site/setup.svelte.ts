// The setup wizard (README "Site access and pairing", Setup): a new site isn't set up until it
// finishes, and one PC holds the setup meanwhile. Two steps (Svelte 5 runes, unit tested):
//
// 1. Library: "Start a new library" (names the collection this server shows) or "Import from
//    ProPresenter" (the app's own importer, injected: Oriel's; the web admin panel says where
//    to do it instead). "Skip for now" goes on without either.
// 2. Access setup + admin password → `POST /site/setup` (`FinishSetup`): the password is needed
//    for Operator PCs + admin password unless one is set already.
//
// The wizard can be left ("Finish later") at any step: it shows again at the next connection
// while the site isn't set up. Everyone else sees "This site is being set up from <PC>", and
// an admin can take the setup over.

import type { AccessSetup, FinishSetup, SiteRole, SiteSetupState } from "$protocol";
import { ADMIN_PASSWORD_MIN } from "../pages/site/access";

/** What the setup shows this window: nothing (set up, or unknown), the wizard (it holds the
 *  setup) or who holds it. */
export type SetupView = "none" | "wizard" | "held";

export function setupView(setup: SiteSetupState | null | undefined): SetupView {
  if (!setup || setup.setUp) return "none";
  return setup.youHold ? "wizard" : "held";
}

/** "This site is being set up from <PC>" (or that nobody holds it yet). */
export function heldText(setup: Pick<SiteSetupState, "holder"> | null | undefined): string {
  const h = setup?.holder;
  if (!h) return "This site isn't set up yet. The first PC that pairs sets it up.";
  return h.pcId ? `This site is being set up from ${h.name}.` : `This site is being set up on the server machine (${h.name}).`;
}

/** An admin may take the setup over (its holder went away). */
export function canTakeOver(role: SiteRole | null | undefined): boolean {
  return role === "admin";
}

/** The importer the app offers in step 1 (Oriel's ProPresenter import), when it has one. */
export type ImportProPresenter = (opts: { collectionName?: string }) => void;

/** What the wizard asks of the server. */
export interface SetupActions {
  /** Names the library this server shows (step 1, "Start a new library"). True, or what went wrong. */
  nameLibrary(name: string): Promise<true | string>;
  /** `POST /site/setup`. True, or what went wrong. */
  finish(body: FinishSetup): Promise<true | string>;
}

export type SetupStep = "library" | "access";

/**
 * The `FinishSetup` body for the choices, or what is missing. `adminPasswordSet`: one is set
 * already (then a password typed changes it, and none keeps it).
 */
export function finishBody(access: AccessSetup, password: string, again: string, adminPasswordSet: boolean): FinishSetup | string {
  const typed = password.length > 0 || again.length > 0;
  if (access === "operatorPcs" && !adminPasswordSet && !typed) return "Operator PCs unlock admin with the admin password: choose one.";
  if (typed) {
    if ([...password].length < ADMIN_PASSWORD_MIN) return `The admin password needs at least ${ADMIN_PASSWORD_MIN} characters.`;
    if (password !== again) return "The two passwords differ.";
  }
  return typed ? { access, adminPassword: password } : { access };
}

export class SetupWizard {
  step = $state<SetupStep>("library");
  /** Step 1's choice. */
  library = $state<"new" | "import">("new");
  collectionName = $state("");
  access = $state<AccessSetup>("operatorPcs");
  password = $state("");
  again = $state("");
  busy = $state(false);
  error = $state<string | null>(null);
  /** The wizard finished: the site is set up. */
  done = $state(false);

  constructor(
    private readonly actions: SetupActions,
    /** The app's ProPresenter importer (absent: the option isn't offered here). */
    readonly importProPresenter?: ImportProPresenter,
    collectionName = "",
  ) {
    this.collectionName = collectionName;
  }

  /** Step 1: names the library, or starts the importer, then step 2. */
  async continueLibrary(): Promise<void> {
    if (this.busy) return;
    this.error = null;
    if (this.library === "import") {
      if (!this.importProPresenter) return;
      const name = this.collectionName.trim();
      this.importProPresenter(name ? { collectionName: name } : {});
      this.step = "access";
      return;
    }
    const name = this.collectionName.trim();
    if (!name) {
      this.error = "Give the library a name.";
      return;
    }
    this.busy = true;
    const r = await this.actions.nameLibrary(name);
    this.busy = false;
    if (r !== true) {
      this.error = r;
      return;
    }
    this.step = "access";
  }

  /** Step 1 later: on to the access setup. */
  skipLibrary(): void {
    this.error = null;
    this.step = "access";
  }

  back(): void {
    this.error = null;
    this.step = "library";
  }

  /** What step 2 still needs, or null. */
  problem(adminPasswordSet: boolean): string | null {
    const b = finishBody(this.access, this.password, this.again, adminPasswordSet);
    return typeof b === "string" ? b : null;
  }

  /** Step 2: `POST /site/setup`. True when the site is set up. */
  async finish(adminPasswordSet: boolean): Promise<boolean> {
    if (this.busy) return false;
    const body = finishBody(this.access, this.password, this.again, adminPasswordSet);
    if (typeof body === "string") {
      this.error = body;
      return false;
    }
    this.error = null;
    this.busy = true;
    const r = await this.actions.finish(body);
    this.busy = false;
    if (r !== true) {
      this.error = r;
      return false;
    }
    this.password = "";
    this.again = "";
    this.done = true;
    return true;
  }
}
