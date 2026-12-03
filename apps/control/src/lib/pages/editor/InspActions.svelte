<script lang="ts">
  // Inspector, Slide tab: the slide's actions (run in order when the slide is triggered), in the
  // action editor macros use too (ActionList). Every change is one edit op (one undo step).
  import type { Slide, SlideAction } from "$protocol";
  import type { EditState } from "../../edit/editState.svelte";
  import { session } from "../../state/session.svelte";
  import ActionList from "../../components/ActionList.svelte";
  import { addActionOp, moveActionOp, removeActionOp, setActionOp } from "../../edit/actions";

  let { st, slide }: { st: EditState; slide: Slide } = $props();

  let actions = $derived(slide.actions ?? []);
  let open = $state<string | null>(null);

  function add(a: SlideAction, label: string) {
    return st.run(label, [addActionOp(slide.id, actions, a)]);
  }
  function set(a: SlideAction, label: string) {
    void st.run(label, [setActionOp(slide.id, a)]);
  }
  function move(i: number, d: -1 | 1) {
    const op = moveActionOp(slide.id, actions, i, d);
    if (op) void st.run("Move Action", [op]);
  }
  function remove(a: SlideAction) {
    void st.run("Remove Action", [removeActionOp(slide.id, a.id)]);
  }
</script>

<div class="sec" data-testid="slide-actions">
  <ActionList {actions} conn={session.conn} bind:open note="No actions. Actions run in order when the slide is triggered." onadd={add} onset={set} onmove={move} onremove={remove} />
</div>
