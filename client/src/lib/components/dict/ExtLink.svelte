<script lang="ts">
  // External page (source attribution links): opened in the system browser.
  import type { Snippet } from "svelte";
  import { invoke } from "@tauri-apps/api/core";

  let { href, children, class: cls = "" }: { href: string; children: Snippet; class?: string } = $props();

  function open(e: MouseEvent) {
    e.preventDefault();
    invoke("open_external", { url: href }).catch(() => {});
  }
</script>

<a class="ext {cls}" {href} target="_blank" rel="noreferrer" onclick={open}>{@render children()}</a>

<style>
  .ext {
    color: var(--amber-ink);
    text-decoration: none;
    font-weight: 600;
  }
  .ext:hover {
    text-decoration: underline;
  }
</style>
