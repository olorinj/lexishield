<script>
  import { createEventDispatcher } from "svelte";
  import { fade } from "svelte/transition";

  export let toast = null; // { message: string, type: "error" | "warning" | "info" | "success" }
  export let closeLabel = "Close";

  const dispatch = createEventDispatcher();
</script>

{#if toast}
  <div
    class="fixed bottom-4 right-4 z-[85] max-w-md rounded-xl border px-4 py-3 shadow-2xl backdrop-blur-md flex items-start gap-3 text-xs {toast.type === 'error'
      ? 'bg-rose-50/95 dark:bg-rose-950/95 border-rose-300 dark:border-rose-500/40 text-rose-900 dark:text-rose-100'
      : toast.type === 'warning'
      ? 'bg-amber-50/95 dark:bg-amber-950/95 border-amber-300 dark:border-amber-500/40 text-amber-900 dark:text-amber-100'
      : 'bg-emerald-50/95 dark:bg-emerald-950/95 border-emerald-300 dark:border-emerald-500/40 text-emerald-900 dark:text-emerald-100'}"
    role={toast.type === "error" ? "alert" : "status"}
    aria-live={toast.type === "error" ? "assertive" : "polite"}
    transition:fade={{ duration: 140 }}
  >
    <span class="text-base leading-none shrink-0" aria-hidden="true">
      {toast.type === "error" ? "⛔" : toast.type === "warning" ? "⚠️" : "✅"}
    </span>
    <span class="flex-1 whitespace-pre-wrap break-words leading-relaxed font-medium">
      {toast.message}
    </span>
    <button
      type="button"
      on:click={() => dispatch("close")}
      class="px-1.5 py-0.5 rounded font-bold opacity-70 hover:opacity-100 focus:outline-none focus:ring-2 focus:ring-current"
      aria-label={closeLabel}
      title={closeLabel}
    >
      ✕
    </button>
  </div>
{/if}

