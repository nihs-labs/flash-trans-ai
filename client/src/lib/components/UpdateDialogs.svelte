<script lang="ts">
  // Release notes dialogs: user-opened ("before"/"all") and the one-time
  // "Đã cập nhật" after an update (AC-013-15/16/18).
  import ReleaseNotesDialog from "./ReleaseNotesDialog.svelte";
  import { distribution } from "$lib/distribution.svelte";
  import { update } from "$lib/update.svelte";

  // SPEC-057 AC-057-14: the Store build shows no release notes or "what is new" dialog.
  const v = $derived(distribution.isStore ? null : update.view);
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
