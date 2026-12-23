<script lang="ts">
  // Staršie preklady (karta Titulky a preklad): čím sú videá preložené, čo sa dá zlepšiť, ukážka
  // originál / doterajší / nový preklad a výmena na mieste po súhlase; návrat predošlého prekladu.
  import { untrack } from 'svelte'
  import { app, skus, toast } from '../lib/app.svelte'
  import { dlzka, pocet } from '../lib/format'
  import type { StarsiSubor } from '../lib/typy'
  import Ikona from '../components/Ikona.svelte'
  import Kometa from '../components/Kometa.svelte'
  import Okno from '../components/Okno.svelte'

  /** Koľko riadkov skupiny ukázať (priečinok môže mať tisíce videí). */
  const KROK = 100

  let subory = $state<StarsiSubor[]>([])
  let cesty = $state<string[]>([])
  let oznacene = $state<Set<string>>(new Set())
  let cesta = $state('')
  let nacitava = $state(false)
  let pridava = $state(false)
  let ukazane = $state<Record<string, number>>({ zlepsit: KROK, znova: KROK, preskocit: KROK })
  /** poradie videa v ukážke */
  let ktore = $state(0)
  let ukazkaOtvorena = $state(false)

  const rad = $derived(app.stav?.preklady)
  const ukazka = $derived(ukazkaOtvorena ? rad?.ukazka : null)
  const zlepsit = $derived(subory.filter((s) => s.stav === 'zlepsit'))
  const znova = $derived(subory.filter((s) => s.stav === 'znova'))
  const preskocit = $derived(subory.filter((s) => s.stav === 'preskocit'))
  const vybrane = $derived(subory.filter((s) => oznacene.has(s.cesta)))

  /** Jazyky, ktoré sa pri súbore vymenia: čo sa dá zlepšiť, inak všetky strojové preklady. */
  function jazyky(s: StarsiSubor): string[] {
    return s.preklady.filter((p) => p.ponuka === s.stav).map((p) => p.jazyk)
  }
  const naVymenu = (s: StarsiSubor) => ({ cesta: s.cesta, jazyky: jazyky(s) })
  const kody = (j: string[]) => j.map((k) => (k === 'cs' ? 'CZ' : k.toUpperCase())).join(', ')

  async function nacitat(nove: string[], odznova = false) {
    if (!nove.length) return
    nacitava = true
    const r = await skus<{ subory: StarsiSubor[] }>('preklady_starsie', nove)
    nacitava = false
    if (!r) return
    // samo sa označí len to, pri čom sa zlepšenie čaká; čo už v zozname bolo, ostane podľa človeka
    const o = new Set(oznacene)
    for (const s of r.subory) {
      if (s.stav === 'preskocit') o.delete(s.cesta)
      else if (s.stav === 'zlepsit' && !subory.some((x) => x.cesta === s.cesta)) o.add(s.cesta)
    }
    const stare = odznova ? [] : subory.filter((s) => !r.subory.some((x) => x.cesta === s.cesta))
    subory = [...stare, ...r.subory]
    cesty = odznova ? nove : [...new Set([...cesty, ...nove])]
    oznacene = new Set([...o].filter((c) => subory.some((s) => s.cesta === c)))
    if (!r.subory.length) toast('Nenašli sa žiadne videá (MKV, MP4) ani titulky (.srt).', 'chyba')
  }

  // keď výmena v rade skončí, zoznam sa obnoví (nie počas ukážky)
  const skoncenych = $derived((rad?.ulohy ?? []).filter((u) => u.druh && !['caka', 'bezi'].includes(u.stav)).length)
  let videnych = 0
  $effect(() => {
    const n = skoncenych
    const obnovit = n > videnych && cesty.length > 0 && !ukazkaOtvorena
    if (!obnovit && n > videnych && ukazkaOtvorena) return
    videnych = n
    if (obnovit) untrack(() => nacitat(cesty, true))
  })

  async function vybrat(priecinky: boolean) {
    const r = await skus<string[]>('preklady_vybrat', priecinky, true)
    if (r?.length) await nacitat(r)
  }

  function nacitatCestu(e: SubmitEvent) {
    e.preventDefault()
    const c = cesta.trim()
    if (!c) return
    cesta = ''
    nacitat([c])
  }

  function prepni(c: string) {
    const o = new Set(oznacene)
    if (o.has(c)) o.delete(c)
    else o.add(c)
    oznacene = o
  }

  function prepniSkupinu(skupina: StarsiSubor[], zapnut: boolean) {
    const o = new Set(oznacene)
    for (const s of skupina) {
      if (zapnut) o.add(s.cesta)
      else o.delete(s.cesta)
    }
    oznacene = o
  }

  function ukaz(i: number) {
    const s = vybrane[i]
    if (!s) return
    ktore = i
    ukazkaOtvorena = true
    skus('preklady_ukazka', naVymenu(s))
  }

  function zavriet() {
    ukazkaOtvorena = false
    skus('preklady_ukazka_zavriet')
  }

  async function vymenit() {
    pridava = true
    const r = await skus<{ pridane: number; chyby: string[] }>('preklady_vymenit', vybrane.map(naVymenu))
    pridava = false
    if (!r) return
    zavriet()
    if (r.pridane) toast(`Do radu prekladov: ${pocet(r.pridane, 'súbor', 'súbory', 'súborov')}. Videá ostanú na mieste.`, 'ok')
    if (r.chyby.length) toast(`Nevymenia sa: ${r.chyby.join('; ')}`, 'chyba')
    await nacitat(cesty, true)
  }

  async function vratit(s: StarsiSubor, id: string) {
    if (await skus<string>('preklady_vratit', id, s.cesta)) {
      toast('Predošlý preklad sa vráti – je v rade prekladov.', 'ok')
      await nacitat(cesty, true)
    }
  }
</script>

{#snippet riadok(s: StarsiSubor)}
  <li>
    {#if s.stav !== 'preskocit'}
      <input type="checkbox" checked={oznacene.has(s.cesta)} onchange={() => prepni(s.cesta)} aria-label="Vymeniť preklad {s.meno}" />
    {:else}
      <span></span>
    {/if}
    <div class="text">
      <div class="nazov">
        <strong class="vyber-text" title={s.cesta}>{s.meno}</strong>
        {#if s.priecinok}<span class="male tlmene">{s.priecinok}</span>{/if}
        {#each s.predosle as p (p.id)}
          <button class="tl male-tl" onclick={() => vratit(s, p.id)}
            >Vrátiť predošlý preklad{s.predosle.length > 1 ? ` (${kody(p.jazyky)})` : ''}</button
          >
        {/each}
      </div>
      {#if s.dovod}<span class="male tlmene">Preskočí sa: {s.dovod}</span>{/if}
      {#each s.preklady as p (p.jazyk)}
        <span class="male tlmene">
          <b>{kody([p.jazyk])}</b> {p.cim}{p.vedla ? ' (.srt vedľa videa)' : ''}{#if !s.dovod}{' '}– <span class:zlepsi={p.ponuka === 'zlepsit'}>{p.dovod}</span>{#if p.ponuka !== s.stav}{' '}(ostane){/if}{/if}
          {#if p.kopie.length && !s.dovod && p.ponuka === s.stav}<br />Vymení sa tiež: {p.kopie.join(', ')}{/if}
        </span>
      {/each}
      {#if s.ine.length && s.stav !== 'preskocit'}<span class="male tlmene">Bez zmeny ostanú: {s.ine.join(', ')}</span>{/if}
    </div>
  </li>
{/snippet}

{#snippet zoznam(id: string, polozky: StarsiSubor[])}
  <ul class="subory">
    {#each polozky.slice(0, ukazane[id]) as s (s.cesta)}{@render riadok(s)}{/each}
  </ul>
  {#if polozky.length > ukazane[id]}
    <button class="tl tiche" onclick={() => (ukazane[id] += 5 * KROK)}>
      Ukázať ďalšie (ešte {polozky.length - ukazane[id]})
    </button>
  {/if}
{/snippet}

<section class="plocha krok" aria-labelledby="h-starsie">
  <h2 id="h-starsie"><span class="cislo">1</span> Vyber už preložené videá</h2>
  <p class="male tlmene">
    Preklady sa časom zlepšujú. Vyber video, priečinok kanála alebo celé „3 Preložené“ – Kometa ukáže, čím sú titulky
    preložené a čo sa dá zlepšiť. Nič sa nesťahuje a videá ostanú, kde sú.
  </p>
  <div class="vyber-suborov">
    <button class="tl" disabled={nacitava || !rad?.priecinok} onclick={() => nacitat([rad?.prelozene ?? ''])}>
      <Ikona meno="priecinok" velkost={16} /> Celé „3 Preložené“
    </button>
    <button class="tl" onclick={() => vybrat(true)} disabled={nacitava}>
      <Ikona meno="priecinok" velkost={16} /> Pridať priečinok…
    </button>
    <button class="tl" onclick={() => vybrat(false)} disabled={nacitava}>
      <Ikona meno="subor" velkost={16} /> Pridať súbory…
    </button>
  </div>
  <form class="cesta" onsubmit={nacitatCestu}>
    <label class="skryte" for="starsie-cesta">Cesta k súboru alebo priečinku</label>
    <input id="starsie-cesta" class="pole" bind:value={cesta} placeholder="alebo vlož cestu k súboru či priečinku"
      autocomplete="off" spellcheck="false" />
    <button class="tl" type="submit" disabled={nacitava || !cesta.trim()}>Načítať</button>
  </form>
  {#if nacitava}<p class="male tlmene" role="status">Zisťujem, čím sú videá preložené…</p>{/if}
  {#if subory.length}
    <div class="hlava">
      <span class="male tlmene">{pocet(subory.length, 'súbor', 'súbory', 'súborov')}, označené {vybrane.length}</span>
      <button class="tl tiche" onclick={() => ((subory = []), (cesty = []), (oznacene = new Set()))}>
        <Ikona meno="vycistit" velkost={16} /> Vyčistiť zoznam
      </button>
    </div>
    <div class="skupina" role="group" aria-labelledby="h-zlepsit">
      <div class="hlava">
        <h3 id="h-zlepsit">Dá sa zlepšiť ({zlepsit.length})</h3>
        {#if zlepsit.length}
          <label class="volba male">
            <input type="checkbox" checked={zlepsit.every((s) => oznacene.has(s.cesta))}
              onchange={(e) => prepniSkupinu(zlepsit, (e.currentTarget as HTMLInputElement).checked)} />
            Všetky
          </label>
        {/if}
      </div>
      {#if zlepsit.length}{@render zoznam('zlepsit', zlepsit)}{:else}
        <p class="male tlmene">Lepší preklad zatiaľ nie je. Keď novšia Kometa dostane lepší model, videá sa ukážu tu.</p>
      {/if}
    </div>
    {#if znova.length}
      <details class="skupina" open={!zlepsit.length}>
        <summary><h3>Preložiť znova na želanie ({znova.length})</h3></summary>
        <p class="male tlmene">
          Pri týchto Kometa nevie povedať, či bude nový preklad lepší. Označ ich, len ak ho chceš aj tak – napríklad namiesto
          prekladu YouTube alebo kvôli novému rozdeleniu titulkov do riadkov.
        </p>
        <label class="volba male">
          <input type="checkbox" checked={znova.every((s) => oznacene.has(s.cesta))}
            onchange={(e) => prepniSkupinu(znova, (e.currentTarget as HTMLInputElement).checked)} />
          Všetky
        </label>
        {@render zoznam('znova', znova)}
      </details>
    {/if}
    {#if preskocit.length}
      <details class="skupina" open={preskocit.length === subory.length}>
        <summary><h3>Preskočí sa ({preskocit.length})</h3></summary>
        {@render zoznam('preskocit', preskocit)}
      </details>
    {/if}
  {/if}
</section>

<section class="plocha krok" aria-labelledby="h-vymena">
  <h2 id="h-vymena"><span class="cislo">2</span> Pozri si ukážku a potvrď</h2>
  <div class="pata">
    <span class="male tlmene">
      Prekladá sa z titulkov originálu vo videu, vždy v presnom režime. Mení sa len strojový preklad – titulky autora,
      originál a prepis dabingu ostanú. Doterajší preklad sa odloží a dá sa vrátiť.
    </span>
    <button class="tl hlavne" disabled={!vybrane.length || nacitava} onclick={() => ukaz(0)}>
      <Ikona meno="hladat" velkost={16} />
      Ukázať, čo sa zmení{vybrane.length ? ` (${pocet(vybrane.length, 'súbor', 'súbory', 'súborov')})` : ''}
    </button>
  </div>
</section>

{#if ukazkaOtvorena}
  <Okno nazov="Ukážka nového prekladu" popis={vybrane[ktore]?.meno ?? ''} sirka={900} {zavriet}>
    {#if !ukazka || ukazka.stav === 'bezi'}
      <p role="status">Prekladám pár viet na ukážku…</p>
      <Kometa hodnota={null} stav="bezi" popis="Pripravuje sa ukážka" />
    {:else if ukazka.stav === 'chyba'}
      <p class="chyba-text" role="alert">Ukážka sa nepodarila: {ukazka.chyba}</p>
    {:else}
      <p class="male tlmene">Zatiaľ sa nič nezmenilo. Pár miest z videa – originál, doterajší a nový preklad:</p>
      {#if ukazka.poznamka}<p class="male">{ukazka.poznamka}</p>{/if}
      <ol class="miesta">
        {#each ukazka.miesta as m (m.od)}
          <li>
            <p class="original"><span class="male tlmene cisla">{dlzka(m.od / 1000)}</span> {m.original}</p>
            {#each m.preklady as p (p.jazyk)}
              <dl>
                <dt class="male tlmene">{kody([p.jazyk])} teraz</dt>
                <dd>{p.stary || '–'}</dd>
                <dt class="male">{kody([p.jazyk])} nový</dt>
                <dd class:nove={!p.ostane_stary}>
                  {#if p.novy === p.stary}<span class="tlmene">rovnaký text</span>{:else}{p.novy || '–'}{/if}
                  {#if p.chyby.length}
                    <span class="male chyba-text">{p.chyby.join(', ')}{p.ostane_stary ? ' – tu ostane doterajší text' : ''}</span>
                  {/if}
                </dd>
              </dl>
            {/each}
          </li>
        {/each}
      </ol>
      <p class="male tlmene">
        Kde bude mať nový preklad zjavnú chybu (chýbajúce číslo, azbuka, stratený zápor…), ostane doterajší text.
      </p>
    {/if}
    {#snippet pata()}
      {#if vybrane.length > 1}
        <button class="tl tiche" onclick={() => ukaz((ktore + 1) % vybrane.length)}>Ukážka z iného videa</button>
      {/if}
      <button class="tl" onclick={zavriet}>Zrušiť</button>
      <button class="tl hlavne" disabled={pridava || ukazka?.stav !== 'hotovo'} onclick={vymenit}>
        Vymeniť preklad pri {pocet(vybrane.length, 'súbore', 'súboroch', 'súboroch')}
      </button>
    {/snippet}
  </Okno>
{/if}

<style>
  .krok {
    display: grid;
    gap: var(--s3);
    margin-top: var(--s5);
    padding: var(--s5);
  }
  .krok h2 {
    display: flex;
    align-items: center;
    gap: var(--s2);
    font-size: var(--t-l);
  }
  h3 {
    display: inline;
    font-size: var(--t-m);
  }
  .cislo {
    display: inline-grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border-radius: 50%;
    background: var(--accent);
    color: var(--on-accent);
    font-size: var(--t-s);
  }
  .vyber-suborov,
  .cesta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2) var(--s4);
  }
  .cesta .pole {
    flex: 1;
    min-width: 240px;
  }
  .hlava,
  .pata {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s2) var(--s3);
  }
  .pata span {
    flex: 1;
    min-width: 240px;
  }
  .volba {
    display: inline-flex;
    align-items: center;
    gap: var(--s2);
    cursor: pointer;
  }
  .skupina {
    display: grid;
    gap: var(--s2);
    padding-top: var(--s2);
    border-top: 1px solid var(--line);
  }
  summary {
    cursor: pointer;
  }
  .subory {
    display: grid;
    gap: 2px;
    max-height: 420px;
    overflow: auto;
    list-style: none;
    padding: 0;
    margin: 0;
  }
  .subory > li {
    display: grid;
    grid-template-columns: 16px 1fr;
    gap: var(--s3);
    align-items: start;
    padding: var(--s2) var(--s3);
    border-radius: var(--r-ctl);
  }
  .subory > li:hover {
    background: var(--sunken);
  }
  .subory > li > input {
    margin-top: 3px;
  }
  .text {
    display: grid;
    gap: 2px;
    min-width: 0;
  }
  .nazov {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--s1) var(--s3);
  }
  .zlepsi {
    color: var(--ok);
  }
  .male-tl {
    height: 28px;
    padding: 0 var(--s3);
  }
  .chyba-text {
    color: var(--err);
  }
  .miesta {
    display: grid;
    gap: var(--s3);
    list-style: none;
    padding: 0;
    margin: var(--s3) 0;
  }
  .miesta > li {
    display: grid;
    gap: var(--s2);
    padding: var(--s3) var(--s4);
    border-radius: var(--r-ctl);
    background: var(--sunken);
  }
  .original {
    font-style: italic;
  }
  dl {
    display: grid;
    grid-template-columns: 5.5em 1fr;
    gap: 2px var(--s3);
    margin: 0;
  }
  dt {
    align-self: baseline;
  }
  dd {
    margin: 0;
  }
  dd.nove {
    font-weight: 600;
  }
  dd .chyba-text {
    display: block;
    font-weight: 400;
  }
</style>
