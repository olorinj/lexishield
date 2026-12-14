<script>
  import { createEventDispatcher } from "svelte";
  import { fade } from "svelte/transition";

  export let open = false;
  export let title = "";
  export let message = "";
  export let confirmLabel = "Confirm";
  export let cancelLabel = "Cancel";
  export let danger = false;

  const dispatch = createEventDispatcher();

  function handleKeydown(e) {
    if (!open) return;
    if (e.key === "Escape") {
      e.preventDefault();
      dispatch("cancel");
    } else if (e.key === "Enter") {
      e.preventDefault();
      dispatch("confirm");
    }
  }
</script>

<svelte:window on:keydown={handleKeydown} />

{#if open}
  <div
    class="fixed inset-0 z-[90] flex items-center justify-center bg-slate-950/60 backdrop-blur-sm p-4"
    role="dialog"
    aria-modal="true"
    aria-labelledby="confirm-modal-title"
    transition:fade={{ duration: 120 }}
  >
    <div
      class="w-full max-w-md rounded-2xl border border-slate-300 dark:border-white/15 bg-white dark:bg-slate-900 shadow-2xl p-5 space-y-4"
    >
      <div class="flex items-start gap-3">
        <span class="text-xl shrink-0" aria-hidden="true">{danger ? "⚠️" : "❓"}</span>
        <div class="min-w-0 flex-1 space-y-1">
          {#if title}
            <h3
              id="confirm-modal-title"
              class="text-sm font-bold text-slate-900 dark:text-slate-100"
            >
              {title}
            </h3>
          {/if}
          <p class="text-xs text-slate-700 dark:text-slate-300 whitespace-pre-wrap break-words leading-relaxed">
            {message}
          </p>
        </div>
      </div>

      <div class="flex items-center justify-end gap-2 pt-2 border-t border-slate-200 dark:border-white/10">
        <button
          type="button"
          on:click={() => dispatch("cancel")}
          class="px-3.5 py-1.5 rounded-xl text-xs font-semibold border border-slate-300 dark:border-white/15 bg-slate-100 dark:bg-white/5 text-slate-700 dark:text-slate-200 hover:bg-slate-200 dark:hover:bg-white/10 focus:outline-none focus:ring-2 focus:ring-primary-500 transition"
        >
          {cancelLabel}
        </button>
        <button
          type="button"
          on:click={() => dispatch("confirm")}
          class="px-3.5 py-1.5 rounded-xl text-xs font-bold text-white shadow-sm focus:outline-none focus:ring-2 focus:ring-offset-1 transition {danger
            ? 'bg-rose-600 hover:bg-rose-500 focus:ring-rose-500'
            : 'bg-primary-600 hover:bg-primary-500 focus:ring-primary-500'}"
        >
          {confirmLabel}
        </button>
      </div>
    </div>
  </div>
{/if}

