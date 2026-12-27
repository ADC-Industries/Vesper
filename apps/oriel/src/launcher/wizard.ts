// The setup's footer for each step: its main button (words, what it does, whether it can be
// pressed), its Back button and its note, as the hand-written window worked them out.

import * as L from "./logic";
import type { LauncherState } from "./state.svelte";

export type FootAct = "next" | "apply" | "install-skip" | "to-done" | "to-join" | "join" | "join-tv" | "done-oriel" | "done-close";
export type BackAct = "back" | "run-cancel" | "join-cancel";

export interface Footer {
  label: string;
  act: FootAct;
  off: boolean;
  note: string;
  back: boolean;
  backLabel: string;
  backAct: BackAct;
}

/** The step shown (a step the order no longer has falls back to the second). */
export function shownStep(st: LauncherState): L.StepId {
  const { order, idx } = st.steps();
  return order[idx]!;
}

export function footerFor(st: LauncherState): Footer {
  const wz = st.wz!;
  const { idx } = st.steps();
  const step = shownStep(st);
  const f: Footer = { label: "Next", off: false, note: "", back: idx > 0 && step !== "done", backLabel: "Back", act: "next", backAct: "back" };
  const found = st.foundSites;
  const nameBad = wz.pcName !== null && !!L.pcNameProblem(wz.pcName);
  const joined = st.ov?.setup.join.state === "joined" && !wz.joinedBy;
  switch (joined && step === "join" ? "done" : step) {
    case "role": {
      f.off = !st.machine || st.roleOffHere(st.roleNow());
      f.note = st.sites === "looking" ? "Looking on this network…" : found.length ? `Found ${found[0]!.name} on this network` : "No Vesper server found on this network yet";
      break;
    }
    case "server": {
      const mode = st.siteMode();
      const target = st.joinTarget();
      if (mode === "restore") {
        const several = (wz.cloudInfo?.locations.length ?? 0) > 1 && !wz.cloud.location;
        f.off = wz.backupFrom === "cloud" ? !wz.cloudInfo || several : !wz.backupInfo;
        f.note = !f.off ? "Next: install, then the server is brought back" : wz.backupFrom === "file" ? "Choose the backup and check it" : several ? "Choose the storage" : "Say where the backups are";
        break;
      }
      f.off = (mode === "new" ? !wz.siteName.trim() : !target) || nameBad;
      f.note = f.off ? (mode === "new" ? "Give the site a name" : "Choose the site, or type its server's name") : "Next: install" + (mode === "join" ? ", then this PC joins the site" : "");
      break;
    }
    case "review": {
      const r = wz.review;
      f.label = "Make these changes";
      f.act = "apply";
      f.off = !r || !!r.nothing || (!!r.needsConfirm && !wz.warnOk) || wz.busy;
      f.note = r?.nothing ? "Nothing changes" : "Takes a few minutes";
      break;
    }
    case "install": {
      const phase = st.installPhase();
      const creates = L.isServerRole(st.roleNow());
      if (phase === "ready") {
        const r = wz.review;
        const adds = r ? r.installed.filter((x) => x.key !== "codex") : [];
        const src = wz.source || st.machine?.source || "auto";
        const total = r?.downloadBytes;
        const filesOk = wz.files.some((x) => x.ok);
        f.label = r?.nothing ? "Skip for now" : "Install";
        f.act = r?.nothing ? "install-skip" : "apply";
        f.off = !r || wz.busy || wz.uploading || (!!r.needsConfirm && !wz.warnOk) || (src === "file" && !filesOk);
        f.note = !r
          ? wz.reviewError
            ? "Fix the choice above"
            : "Working out what to install…"
          : r.nothing
            ? "Nothing new to install. You can install from the Launcher later."
            : r.needsConfirm && !wz.warnOk
              ? "Tick “I understand” above to go on"
              : src === "file" && !filesOk
                ? "Choose the installers and their .minisig files"
                : `${adds.length} item${adds.length === 1 ? "" : "s"}${total ? " · " + L.mb(total) : ""}`;
      } else if (phase === "run") {
        f.label = wz.manage ? "Working…" : "Installing…";
        f.off = true;
        f.back = true;
        f.backLabel = "Cancel";
        f.backAct = "run-cancel";
        f.note = "You can keep using this PC while it installs";
        if (st.ov?.run?.google) {
          f.label = "Waiting…";
          f.note = st.ov.run.google.busy ? "Looking for the backup in Google Drive" : "Sign in to Google above to go on";
        }
      } else if (phase === "fail" || phase === "stopped") {
        f.label = "Next";
        f.off = true;
        f.back = true;
        f.backAct = "back";
        f.note = "Nothing was lost. What's already downloaded is kept.";
      } else {
        f.back = false;
        f.note = "Installed";
        f.act = wz.manage || creates ? "to-done" : "to-join";
        f.label = "Next";
      }
      break;
    }
    case "join": {
      const j = st.ov?.setup.join ?? { state: "notJoined" };
      if (j.state === "waiting") {
        f.label = "Waiting…";
        f.off = true;
        f.back = true;
        f.backLabel = "Cancel request";
        f.backAct = "join-cancel";
        f.note = "Waiting for approval in Vesper Site Manager";
        break;
      }
      const target = st.joinTarget();
      const [, codeOk] = L.codeHelp(wz.code);
      if (wz.way === "tv" && st.roleNow() === "display") {
        f.label = "Finish";
        f.act = "join-tv";
        f.note = "The box will ask to join from the TV";
      } else {
        f.label = wz.way === "code" ? "Join with code" : "Ask to join";
        f.act = "join";
        f.off = !target || (wz.way === "code" && !codeOk) || wz.busy;
        f.note = !target ? "Choose a site, or type the server's name" : L.isJoinToken(target.name) ? "Off-site join with the token" : "Joining " + target.name;
      }
      if (wz.busy) f.label = "Joining…";
      if (nameBad) f.off = true;
      f.back = true;
      f.backAct = "back";
      break;
    }
    default: {
      const { ticked } = st.ticks();
      f.back = false;
      f.label = ticked.oriel ? "Open Oriel" : "Close";
      f.act = ticked.oriel ? "done-oriel" : "done-close";
      f.note = "The Launcher stays in the tray, next to the clock";
    }
  }
  return f;
}
