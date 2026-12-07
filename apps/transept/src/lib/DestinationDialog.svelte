<script lang="ts">
  // Add or edit a stream destination (admins): the service (YouTube, Facebook, or a custom
  // RTMP / RTMPS / SRT URL), the stream key (write-only: a kept key shows as "Set ••••1234" with
  // Replace and Remove, never itself), a backup ingest, the quality, adaptive bit rate and
  // whether Go live starts it. The form's checks run first; the server's `error.field` lands on
  // its field.
  import { tick } from "svelte";
  import Loader from "lucide-svelte/icons/loader-circle";
  import KeyRound from "lucide-svelte/icons/key-round";
  import Button from "@vesper/ui/Button.svelte";
  import Dialog from "@vesper/ui/Dialog.svelte";
  import Field from "@vesper/ui/Field.svelte";
  import Segmented from "@vesper/ui/Segmented.svelte";
  import Switch from "@vesper/ui/Switch.svelte";
  import { ApiRequestError, errorText } from "@vesper/client";
  import type { StreamMix, StreamQuality, StreamService, TranseptDestination, TranseptFormat } from "$protocol";
  import { session } from "./session.svelte";
  import { streams } from "./streams.svelte";
  import {
    FACEBOOK_INGEST,
    QUALITIES,
    SERVICES,
    STREAM_MBPS,
    YOUTUBE_BACKUP_INGEST,
    YOUTUBE_INGEST,
    destField,
    destFormFrom,
    destPayload,
    keyText,
    newDestForm,
    qualityName,
    scaledMbps,
    validateDest,
    withService,
    type DestErrors,
    type DestField,
  } from "./streams";

  const IDS: Record<DestField, string> = { name: "dest-name", url: "dest-url", backupUrl: "dest-backup-url", key: "dest-key" };

  let {
    destination,
    taken,
    format,
    onclose,
  }: {
    /** The destination changed; null adds one. */
    destination: TranseptDestination | null;
    /** The other destinations' names. */
    taken: string[];
    format: TranseptFormat | null;
    onclose: () => void;
  } = $props();

  // (the dialog is made afresh for each destination)
  // svelte-ignore state_referenced_locally
  let form = $state(destination ? destFormFrom(destination) : newDestForm("youTube", taken));
  let errors = $state<DestErrors>({});
  let general = $state<string | null>(null);
  let busy = $state(false);

  let platform = $derived(form.service !== "custom");
  let qualities = $derived(QUALITIES.map((q) => ({ value: q, label: `${qualityName(q)} · ${scaledMbps(STREAM_MBPS[q], format)} Mb/s` })));

  function clear(...fields: DestField[]) {
    if (fields.some((f) => errors[f])) {
      const next = { ...errors };
      for (const f of fields) delete next[f];
      errors = next;
    }
  }

  async function showError() {
    await tick();
    const f = (Object.keys(IDS) as DestField[]).find((k) => errors[k]);
    const el = f ? document.getElementById(IDS[f]) : null;
    el?.scrollIntoView({ block: "center" });
    if (el instanceof HTMLInputElement) el.focus();
  }

  async function replaceKey() {
    form.keyMode = "replace";
    form.key = "";
    await tick();
    document.getElementById(IDS.key)?.focus();
  }

  async function submit(e: SubmitEvent) {
    e.preventDefault();
    if (busy) return;
    general = null;
    errors = validateDest(form, taken);
    if (Object.keys(errors).length) return void showError();
    busy = true;
    try {
      if (await streams.saveDestination(destination?.id ?? null, destPayload(form))) onclose();
    } catch (err) {
      const f = err instanceof ApiRequestError ? destField(err.field) : null;
      if (f) {
        errors = { [f]: errorText(err) };
        void showError();
      } else general = errorText(err);
    } finally {
      busy = false;
    }
  }
</script>

<Dialog title={destination ? `Edit ${destination.name}` : "Add a destination"} width={620} escape {onclose}>
  <form id="dest-form" class="form" onsubmit={submit} novalidate data-testid="dest-form">
    <div class="field">
      <span class="lbl">Service</span>
      <Segmented label="Service" options={SERVICES} value={form.service} onchange={(s: StreamService) => ((form = withService(form, s, taken)), clear("url", "backupUrl"))} />
      {#if form.service === "youTube"}
        <p class="hint" data-testid="youtube-note">Signing in to YouTube comes later; paste the stream key from YouTube Studio (Go live ▸ Stream ▸ Stream key).</p>
      {:else if form.service === "facebook"}
        <p class="hint">Paste the stream key from Facebook's Live Producer.</p>
      {:else}
        <p class="hint">Any server that takes RTMP, RTMPS or SRT: a church website's player, a restreaming service, another platform.</p>
      {/if}
    </div>

    <Field label="Name" for="dest-name" error={errors.name}>
      <input id="dest-name" type="text" maxlength={64} bind:value={form.name} oninput={() => clear("name")} autocomplete="off" />
    </Field>

    {#if !platform}
      <Field label="Ingest URL" for="dest-url" error={errors.url} hint="rtmp://, rtmps:// or srt://. An SRT URL's passphrase and stream ID show as *** once saved: leave them so to keep them.">
        <input id="dest-url" type="text" bind:value={form.url} oninput={() => clear("url")} placeholder="rtmps://live.example.org/app" autocomplete="off" spellcheck="false" />
      </Field>
    {:else if form.url}
      <Field label="Ingest URL" for="dest-url" error={errors.url} hint={`Empty: ${form.service === "youTube" ? "YouTube" : "Facebook"}'s own.`}>
        <input id="dest-url" type="text" bind:value={form.url} oninput={() => clear("url")} placeholder={form.service === "youTube" ? YOUTUBE_INGEST : FACEBOOK_INGEST} autocomplete="off" spellcheck="false" />
      </Field>
    {/if}

    <div class="field" id="dest-key-field">
      <span class="lbl">Stream key</span>
      {#if form.keyMode === "keep" && destination?.keySet}
        <div class="key">
          <KeyRound size={14} aria-hidden="true" />
          <span class="kept" data-testid="key-kept">{keyText(destination)}</span>
          <Button size="sm" onclick={() => void replaceKey()} data-testid="key-replace">Replace…</Button>
          <Button size="sm" onclick={() => (form.keyMode = "remove")} data-testid="key-remove">Remove</Button>
        </div>
      {:else if form.keyMode === "remove"}
        <div class="key">
          <span class="kept removed">The key is removed when you save.</span>
          <Button size="sm" onclick={() => (form.keyMode = "keep")}>Undo</Button>
        </div>
      {:else}
        <div class="key">
          <input
            id="dest-key"
            type="password"
            bind:value={form.key}
            oninput={() => clear("key")}
            placeholder={destination?.keySet ? "The new key" : platform ? "Paste the stream key" : "Optional"}
            autocomplete="off"
            spellcheck="false"
            data-testid="key-input"
          />
          {#if destination?.keySet}<Button size="sm" onclick={() => ((form.keyMode = "keep"), (form.key = ""), clear("key"))}>Keep the old key</Button>{/if}
        </div>
      {/if}
      {#if errors.key}
        <p class="hint err" role="alert">{errors.key}</p>
      {:else}
        <p class="hint">Kept on the server only and never shown again. {platform ? "Without a key it can't go live." : "RTMP: added to the URL; SRT: sent as its stream ID."}</p>
      {/if}
    </div>

    <div class="field">
      <Switch label="Send to a backup ingest too" showLabel checked={form.backup} onchange={(v) => ((form.backup = v), clear("backupUrl"))} data-testid="dest-backup" />
      {#if form.backup}
        {#if form.service === "youTube"}
          <Field label="Backup URL" for="dest-backup-url" error={errors.backupUrl} hint="Empty: YouTube's own backup ingest. Viewers switch to it if the main one fails.">
            <input id="dest-backup-url" type="text" bind:value={form.backupUrl} oninput={() => clear("backupUrl")} placeholder={YOUTUBE_BACKUP_INGEST} autocomplete="off" spellcheck="false" />
          </Field>
        {:else}
          <Field label="Backup URL" for="dest-backup-url" error={errors.backupUrl} hint="The platform's backup ingest, sent at the same time with the same key.">
            <input id="dest-backup-url" type="text" bind:value={form.backupUrl} oninput={() => clear("backupUrl")} placeholder="rtmps://backup.example.org/app" autocomplete="off" spellcheck="false" />
          </Field>
        {/if}
        <p class="hint">Sending twice needs twice the upload.</p>
      {/if}
    </div>

    <div class="field">
      <span class="lbl">Quality</span>
      <Segmented label="Quality" options={qualities} value={form.quality} onchange={(q: StreamQuality) => (form.quality = q)} />
      <p class="hint">At the program's format. The upload needs about a third more than this.</p>
    </div>

    {#if session.transept?.vertical?.enabled || form.mix === "vertical"}
      <div class="field" data-testid="dest-mix">
        <span class="lbl">Sends</span>
        <Segmented
          label="Which picture it sends"
          options={[
            { value: "main", label: "Program" },
            { value: "vertical", label: "Vertical version (9:16)" },
          ]}
          value={form.mix}
          onchange={(m: StreamMix) => (form.mix = m)}
        />
        <p class="hint">{form.mix === "vertical" ? "For Shorts and Reels: 1080 × 1920, cut and taken on its own. It goes live only while the vertical version is on." : "The program, as the Switcher's Program shows it."}</p>
      </div>
    {/if}

    <div class="field">
      <Switch label="Lower the bit rate while the upload can't keep up" showLabel checked={form.adaptive} onchange={(v) => (form.adaptive = v)} />
      <Switch label="Ticked for Go live" showLabel checked={form.selected} onchange={(v) => (form.selected = v)} />
    </div>

    {#if general}<p class="error" role="alert">{general}</p>{/if}
  </form>
  {#snippet footer()}
    <Button onclick={onclose}>Cancel</Button>
    <Button type="submit" form="dest-form" variant="primary" disabled={busy} data-testid="dest-save">
      {#if busy}<Loader size={14} class="spin" />{/if}
      {destination ? "Save" : "Add destination"}
    </Button>
  {/snippet}
</Dialog>

<style>
  .form {
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: var(--sp-3);
    align-items: flex-start;
  }
  .lbl {
    font-size: var(--fs-sm);
    color: var(--text-label);
  }
  .hint {
    margin: 0;
    font-size: var(--fs-xs);
    color: var(--text-meta);
    line-height: 1.45;
  }
  .hint.err {
    color: var(--danger-text);
  }
  .key {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
  }
  .key input {
    flex: 1;
    min-width: 0;
  }
  .kept {
    flex: 1;
    font-variant-numeric: tabular-nums;
    letter-spacing: 0.04em;
  }
  .kept.removed {
    color: var(--danger-text);
    letter-spacing: 0;
  }
  .error {
    margin: 0;
    color: var(--danger-text);
  }
</style>
