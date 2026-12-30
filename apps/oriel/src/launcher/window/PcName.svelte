<script lang="ts">
  // This PC's name in the header behind the gear: a click on it (or its pencil) edits it in
  // place. Enter or Save keeps it, Escape or Cancel leaves it as it was.
  import Pencil from "lucide-svelte/icons/pencil";
  import { tick } from "svelte";
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";

  let { st }: { st: LauncherState } = $props();
  let setup = $derived(st.ov!.setup);
  let bad = $derived(st.pcEdit !== null ? L.pcNameProblem(st.pcEdit) : "");
  let same = $derived((st.pcEdit ?? "").trim() === setup.machineName);
  let input = $state<HTMLInputElement>();
  let button = $state<HTMLButtonElement>();

  async function edit() {
    st.pcEdit = setup.machineName;
    await tick();
    input?.select();
  }
  async function close() {
    st.pcEdit = null;
    await tick();
    button?.focus();
  }
  function save() {
    if (bad) return;
    if (same) void close();
    else void st.act(() => st.savePcNameEdit());
  }
</script>

{#if st.pcEdit === null}
  <button type="button" class="name nm" data-act="pc-name-edit" title="Change this PC's name" bind:this={button} onclick={() => void edit()}
    ><span class="t">{setup.machineName}</span><span class="sr">, change the name</span><Pencil size={13} /></button
  >
{:else}
  <div class="edit">
    <input
      class="field"
      id="pcNameEdit"
      type="text"
      aria-label="Name for this PC"
      aria-invalid={!!bad}
      aria-describedby="pcNameEdit-help"
      maxlength="60"
      autocomplete="off"
      bind:this={input}
      value={st.pcEdit}
      oninput={(e) => (st.pcEdit = e.currentTarget.value)}
      onkeydown={(e) => {
        if (e.key === "Enter") save();
        else if (e.key === "Escape") void close();
      }}
    />
    <button type="button" class="btn pri sm" data-act="pc-name-save" disabled={!!bad} onclick={save}>Save</button>
    <button type="button" class="btn sm" data-act="pc-name-cancel" onclick={() => void close()}>Cancel</button>
  </div>
  <span class="help" class:bad id="pcNameEdit-help"
    >{#if bad}{bad}{:else if setup.machineName !== setup.defaultMachineName}<button type="button" class="link" data-act="pc-name-default" onclick={() => void st.act(() => st.defaultPcName())}
        >Use the computer's name ({setup.defaultMachineName})</button
      >{:else}The site sees this PC by this name.{/if}</span
  >
{/if}

<style>
  .name {
    display: flex;
    align-items: center;
    gap: 7px;
    max-width: 100%;
    margin: -2px -6px;
    padding: 2px 6px;
    border: 0;
    border-radius: 6px;
    background: none;
    color: var(--text);
    text-align: left;
    cursor: pointer;
  }
  .name :global(svg) {
    flex: none;
    color: var(--label);
  }
  .name:hover {
    background: var(--overlay);
  }
  .t {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .edit {
    display: flex;
    align-items: center;
    gap: 6px;
  }
  .edit .field {
    width: 170px;
    padding: 4px 8px;
  }
  .help {
    margin-top: 4px;
    font-size: 11.5px;
    color: var(--label);
  }
  .help.bad {
    color: var(--bad-text);
  }
</style>
