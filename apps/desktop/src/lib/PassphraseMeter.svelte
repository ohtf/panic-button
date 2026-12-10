<!--
SPDX-FileCopyrightText: 2026 Open Health Technology Foundation contributors
SPDX-License-Identifier: AGPL-3.0-or-later WITH LicenseRef-PanicButton-app-store-exception

The strength meter under a new recovery passphrase (`spec/04-security.md`,
flow A). Advice only: any passphrase of 12 or more characters is accepted.
The estimate comes from the agent (`crypto::recovery::passphrase_strength`).
-->
<script lang="ts">
  import { api } from "./api";
  import type { PassphraseStrength } from "./types";

  let { pass, context = [] }: { pass: string; context?: string[] } = $props();

  let strength = $state<PassphraseStrength | null>(null);

  $effect(() => {
    const p = pass;
    const c = [...context];
    if (!p) {
      strength = null;
      return;
    }
    let current = true;
    api
      .passphraseStrength(p, c)
      .then((s) => {
        if (current) strength = s;
      })
      .catch(() => {
        if (current) strength = null;
      });
    return () => {
      current = false;
    };
  });

  const text: Record<PassphraseStrength, string> = {
    too_short: "Too short: at least 12 characters.",
    weak: "Weak: easy to guess. Use several words that have nothing to do with the practice.",
    fair: "Fair. Another word or two would make it strong.",
    strong: "Strong.",
  };
  const filled: Record<PassphraseStrength, number> = { too_short: 0, weak: 1, fair: 2, strong: 3 };
</script>

{#if strength}
  <div class="meter {strength}" aria-live="polite">
    <span class="bars" aria-hidden="true">
      {#each [1, 2, 3] as i (i)}<span class:on={filled[strength] >= i}></span>{/each}
    </span>
    <span>{text[strength]}</span>
  </div>
{/if}

<style>
  .meter {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    font-size: 0.875rem;
  }
  .bars {
    display: inline-flex;
    gap: 3px;
  }
  .bars span {
    width: 1.5rem;
    height: 0.4rem;
    border-radius: 2px;
    background: var(--line);
  }
  .weak .on,
  .too_short .on {
    background: var(--status-red);
  }
  .fair .on {
    background: var(--status-amber);
  }
  .strong .on {
    background: var(--status-green);
  }
</style>
