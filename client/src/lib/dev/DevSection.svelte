<script lang="ts">
  import { onMount } from "svelte";
  import { dev } from "./dev.svelte";

  onMount(() => void dev.load());
</script>

<section class="set" data-testid="dev-section">
  <h2>Develop</h2>
  <div class="row">
    <div>
      <div class="d">Chưa có công tắc nào.</div>
    </div>
  </div>
  {#if dev.error}
    <div class="row"><p class="err" role="alert">{dev.error}</p></div>
  {/if}
</section>

<style>
  .set {
    background: var(--surface);
    border: 1px solid var(--line);
    border-radius: var(--radius);
    overflow: hidden;
  }
  h2 {
    margin: 0;
    font-size: 14px;
    font-weight: 600;
    padding: 14px 18px;
  }
  .row {
    display: grid;
    grid-template-columns: minmax(0, 1fr) minmax(160px, 280px);
    gap: 18px;
    padding: 12px 18px;
    border-top: 1px solid var(--line);
    align-items: center;
  }
  .row > * {
    min-width: 0;
  }
  .d {
    font-size: 12px;
    color: var(--muted);
    margin-top: 2px;
    line-height: 1.45;
    overflow-wrap: anywhere;
  }
  .err {
    grid-column: 1 / -1;
    margin: 0;
    font-size: 12.5px;
    color: var(--rose);
  }
  @media (max-width: 639.98px) {
    .row {
      grid-template-columns: minmax(0, 1fr);
      gap: 8px;
    }
  }
</style>
