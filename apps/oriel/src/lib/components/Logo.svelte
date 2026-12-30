<script lang="ts">
  // Oriel's icon. The drawings are packages/ui/src/icons; `packaging/icons.py` makes the installers' files
  // from them.
  import large from "@vesper/ui/icons/oriel.svg";
  import middle from "@vesper/ui/icons/oriel-48.svg";
  import small from "@vesper/ui/icons/oriel-small.svg";

  let { size = 22 }: { size?: number } = $props();
</script>

<img src={size <= 24 ? small : size <= 64 ? middle : large} width={size} height={size} alt="" draggable="false" style="flex:none;display:block" />
