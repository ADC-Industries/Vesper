<script lang="ts">
  // Site Manager's icon. The drawings are packages/ui/src/icons; `packaging/icons.py` makes the installers' files
  // from them.
  import large from "@vesper/ui/icons/site-manager.svg";
  import middle from "@vesper/ui/icons/site-manager-48.svg";
  import small from "@vesper/ui/icons/site-manager-small.svg";

  let { size = 20 }: { size?: number } = $props();
</script>

<img src={size <= 24 ? small : size <= 64 ? middle : large} width={size} height={size} alt="" draggable="false" style="flex:none;display:block" />
