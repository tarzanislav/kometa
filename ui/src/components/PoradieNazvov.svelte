<script lang="ts">
  // Poradie jazykov názvov videí z YouTube: CZ → SK → EN → (vždy) pôvodný názov.
  import { app, nastav } from '../lib/app.svelte'
  import { NAZVY_PREDVOLENE, nazovJazyka } from '../lib/jazyky'
  import { kratkyKod } from '../lib/format'
  import Ikona from './Ikona.svelte'

  const NAJVIAC = 5
  const poradie = $derived(app.nastavenia?.nazvy_jazyky ?? NAZVY_PREDVOLENE)
  const moznosti = $derived((app.init?.nazvy_podporovane ?? NAZVY_PREDVOLENE).filter((k) => !poradie.includes(k)))
  let pridat = $state('')

  function uloz(p: string[]) {
    nastav({ nazvy_jazyky: p })
  }

  function posun(i: number, o: number) {
    const j = i + o
    if (j < 0 || j >= poradie.length) return
    const p = [...poradie]
    ;[p[i], p[j]] = [p[j], p[i]]
    uloz(p)
  }

  const predvolene = $derived(poradie.join(',') === NAZVY_PREDVOLENE.join(','))
</script>

<div class="poradie-nazvov">
  <ol class="cipy" aria-label="Poradie jazykov názvov">
    {#each poradie as k, i (k)}
      <li class="cip-nazov">
        {#if i}<span class="sipka" aria-hidden="true">→</span>{/if}
        <span class="kod" title={nazovJazyka(k)}>{kratkyKod(k)}</span>
        <button class="tl ikona male-tl" aria-label="Posunúť {nazovJazyka(k)} dopredu" disabled={i === 0} onclick={() => posun(i, -1)}>
          <span class="vlavo"><Ikona meno="vpravo" velkost={14} /></span>
        </button>
        <button
          class="tl ikona male-tl"
          aria-label="Posunúť {nazovJazyka(k)} dozadu"
          disabled={i === poradie.length - 1}
          onclick={() => posun(i, 1)}
        >
          <Ikona meno="vpravo" velkost={14} />
        </button>
        <button class="tl ikona male-tl" aria-label="Odobrať {nazovJazyka(k)}" onclick={() => uloz(poradie.filter((x) => x !== k))}>
          <Ikona meno="zavriet" velkost={14} />
        </button>
      </li>
    {/each}
    <li class="cip-nazov orig">
      {#if poradie.length}<span class="sipka" aria-hidden="true">→</span>{/if}
      <span class="kod">pôvodný názov</span>
    </li>
  </ol>
  <div class="ovladanie">
    {#if poradie.length < NAJVIAC && moznosti.length}
      <label class="skryte" for="nazvy-pridat">Pridať jazyk názvov</label>
      <select
        id="nazvy-pridat"
        class="vyber"
        bind:value={pridat}
        onchange={() => {
          if (pridat) uloz([...poradie, pridat])
          pridat = ''
        }}
      >
        <option value="">Pridať jazyk…</option>
        {#each moznosti as k (k)}<option value={k}>{nazovJazyka(k)}</option>{/each}
      </select>
    {/if}
    {#if !predvolene}
      <button class="tl tiche" onclick={() => uloz([...NAZVY_PREDVOLENE])}>Predvolené</button>
    {/if}
  </div>
</div>

<style>
  .poradie-nazvov {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2) var(--s3);
  }
  .cipy {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s1);
    margin: 0;
    padding: 0;
    list-style: none;
  }
  .cip-nazov {
    display: inline-flex;
    align-items: center;
    gap: 2px;
  }
  .kod {
    padding: 2px 8px;
    border-radius: 999px;
    background: var(--accent-soft);
    color: var(--accent-ink);
    font-weight: 700;
    font-size: var(--t-s);
  }
  .orig .kod {
    background: var(--sunken);
    color: var(--ink-2);
    font-weight: 600;
  }
  .sipka {
    color: var(--muted);
    margin: 0 2px;
  }
  .male-tl {
    width: 26px;
    height: 26px;
    min-height: 26px;
    padding: 0;
  }
  .vlavo {
    display: inline-flex;
    transform: rotate(180deg);
  }
  .ovladanie {
    display: flex;
    gap: var(--s2);
    align-items: center;
  }
  .ovladanie .vyber {
    width: 180px;
  }
</style>
