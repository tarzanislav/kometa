<script lang="ts">
  // Priebeh titulkov pri dávkach z Jazykových stôp (kanál, playlist, viac videí):
  // „Titulky: 23/70“ – hotové, čaká, chýba – a doplnenie chýbajúcich do hotových súborov.
  import { app, skus, toast } from '../lib/app.svelte'
  import type { Polozka } from '../lib/typy'
  import Ikona from './Ikona.svelte'

  type Davka = {
    kluc: string
    nazov: string
    spolu: number
    hotove: number
    caka: number
    chyba: Polozka[]
    doplna: number
    /** preklad IRIS: čaká, prekladá sa, preložené, zlyhal */
    preklad: { caka: number; bezi: number; hotove: number; chyba: number }
  }

  const davky = $derived.by(() => {
    const m = new Map<string, Polozka[]>()
    for (const p of app.stav?.polozky ?? []) {
      if (!p.titulky) continue
      const k = p.davka ?? ''
      m.set(k, [...(m.get(k) ?? []), p])
    }
    const out: Davka[] = []
    for (const [kluc, pp] of m) {
      const hotovo = pp.filter((p) => p.stav === 'hotovo')
      const chyba = hotovo.filter((p) => !!p.titulky_chybaju)
      const pr = (s: string) => pp.filter((p) => p.preklad?.stav === s).length
      out.push({
        kluc,
        nazov: kluc.split(/[\\/]/).filter(Boolean).pop() || 'Jazykové stopy',
        spolu: pp.length,
        // čakajúce na preklad IRIS ešte nemajú všetky titulky
        hotove: hotovo.length - chyba.length - pr('caka') - pr('bezi') - pr('chyba'),
        caka: pp.filter((p) => p.stav !== 'hotovo' && p.stav !== 'chyba').length,
        chyba,
        doplna: pp.filter((p) => !!p.krok && p.stav === 'hotovo').length,
        preklad: { caka: pr('caka'), bezi: pr('bezi'), hotove: pr('hotovo'), chyba: pr('chyba') },
      })
    }
    return out
  })

  async function doplnit(d: Davka) {
    const n = await skus<number>('titulky_doplnit', d.chyba.map((p) => p.id))
    if (n) toast(`Dopĺňam titulky pri ${n} videách – šetrne, po jednom.`, 'ok')
    else if (n === 0) toast('Nie je čo doplniť (súbory chýbajú alebo nie sú MKV/MP4).', 'chyba')
  }
</script>

{#each davky as d (d.kluc)}
  <div class="davka male" role="status" aria-label="Titulky – {d.nazov}">
    <Ikona meno="jazyky" velkost={16} />
    <span
      ><strong>Titulky{davky.length > 1 ? ` – ${d.nazov}` : ''}: {d.hotove}/{d.spolu}</strong>
      <span class="tlmene">
        {[
          d.caka && `čaká ${d.caka}`,
          d.chyba.length && `chýba ${d.chyba.length}`,
          d.doplna && `dopĺňa sa ${d.doplna}`,
          d.preklad.bezi && `prekladá IRIS ${d.preklad.bezi}`,
          d.preklad.caka && `čaká na preklad ${d.preklad.caka}`,
          d.preklad.hotove && `preložené ${d.preklad.hotove}`,
          d.preklad.chyba && `preklad zlyhal ${d.preklad.chyba}`,
        ]
          .filter(Boolean)
          .join(' · ')}</span
      ></span
    >
    {#if d.chyba.length > d.doplna}
      <button class="tl male-tl" onclick={() => doplnit(d)}>Doplniť chýbajúce titulky ({d.chyba.length})</button>
    {/if}
  </div>
{/each}

<style>
  .male-tl {
    height: 28px;
    padding: 0 var(--s3);
  }
  .davka {
    display: flex;
    align-items: center;
    gap: var(--s2);
    flex-wrap: wrap;
  }
</style>
