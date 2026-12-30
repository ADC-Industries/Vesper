<script lang="ts">
  // Cantor's icon. The drawings are packages/ui/src/icons; `packaging/icons.py` makes the installers' files
  // from them.
  import large from "@vesper/ui/icons/cantor.svg";
  import middle from "@vesper/ui/icons/cantor-48.svg";
  import small from "@vesper/ui/icons/cantor-small.svg";

  let { size = 20 }: { size?: number } = $props();
</script>

<img src={size <= 24 ? small : size <= 64 ? middle : large} width={size} height={size} alt="" draggable="false" style="flex:none;display:block" />
