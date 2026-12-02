<script lang="ts">
  // "Name for this PC" in the setup (saved before this PC installs or asks to join).
  import * as L from "../logic";
  import type { LauncherState } from "../state.svelte";

  let { st, placeholder }: { st: LauncherState; placeholder: string } = $props();
  let bad = $derived(st.wz && st.wz.pcName !== null ? L.pcNameProblem(st.wz.pcName) : "");
</script>

<label class="lab"
  >Name for this PC<input
    class="field"
    id="pcName"
    type="text"
    value={st.pcName()}
    {placeholder}
    maxlength="60"
    autocomplete="off"
    aria-describedby="pcName-help"
    oninput={(e) => st.wz && (st.wz.pcName = e.currentTarget.value)}
  /><span id="pcName-help" class="hint" style={bad ? "color:var(--bad-text)" : ""}>{bad || "Oriel and the site see this PC by this name."}</span></label
>
