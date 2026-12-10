<script lang="ts">
  // Release notes dialogs: user-opened ("before"/"all") and the one-time
  // "Đã cập nhật" after an update (AC-013-15/16/18).
  import ReleaseNotesDialog from "./ReleaseNotesDialog.svelte";
  import { update } from "$lib/update.svelte";

  const v = $derived(update.view);
</script>

{#if v && update.dialog}
  <ReleaseNotesDialog
    mode={update.dialog === "before" ? (v.status === "required" ? "required" : "before") : "all"}
    current={v.current}
    latest={v.latest}
    oninstall={() => {
      update.dialog = null;
      update.install();
    }}
    onclose={() => {
      if (update.dialog === "before" && v.status === "available") update.dismiss();
      update.dialog = null;
    }}
  />
{:else if v?.just_updated_from && v.status !== "required"}
  <ReleaseNotesDialog
    mode="after"
    current={v.current}
    from={v.just_updated_from}
    onclose={() => update.markSeen()}
  />
{/if}
