<script lang="ts">
  // Karta Titulky a preklad: vlastné videá, titulky aj celé priečinky (napr. z „1 Na preklad“) do radu
  // offline prekladu IRIS; rad prekladov (aj videá z YouTube), Zrušiť preklad, priečinok prekladov.
  // Ďalšie časti: „Staršie preklady“ (StarsiePreklady.svelte) a „Titulky z dabingu“ (TitulkyZDabingu.svelte).
  import { app, skus, toast } from '../lib/app.svelte'
  import { pocet } from '../lib/format'
  import type { UlohaPrekladu } from '../lib/typy'
  import Ikona from '../components/Ikona.svelte'
  import Kometa from '../components/Kometa.svelte'
  import Segment from '../components/Segment.svelte'
  import StarsiePreklady from './StarsiePreklady.svelte'
  import TitulkyZDabingu from './TitulkyZDabingu.svelte'

  interface Stopa {
    index: number
    jazyk: string
    nazov: string
  }
  interface Najdeny {
    cesta: string
    meno: string
    druh: 'video' | 'titulky'
    titulky: Stopa[]
    stopa: number | null
    jazyk: string
    srt_vedla: string
    priecinok: string
    na_preklad: boolean
    chyba: string
  }

  const CIELE: [string, string][] = [
    ['cs', 'CZ – čeština'],
    ['sk', 'SK – slovenčina'],
    ['en', 'EN – angličtina'],
  ]
  const STAVY: Record<UlohaPrekladu['stav'], string> = {
    caka: 'Čaká',
    bezi: 'Prekladá sa',
    hotovo: 'Hotovo',
    chyba: 'Nepodarilo sa',
    zastavene: 'Zastavené',
    zrusene: 'Zrušené',
  }

  const rad = $derived(app.stav?.preklady)
  const ulohy = $derived(rad?.ulohy ?? [])
  const skoncene = $derived(ulohy.some((u) => ['hotovo', 'zastavene', 'zrusene'].includes(u.stav)))
  const jazykyModelov = $derived(app.stav?.preklad?.jazyky ?? [])
  const zapnuty = $derived(app.nastavenia?.preklad_zapnute !== false)
  const jazykyVolby = $derived(app.init?.jazyky_bezne ?? [])

  let cast = $state<'nove' | 'starsie' | 'dabing'>('nove')
  let subory = $state<Najdeny[]>([])
  let oznacene = $state<Set<string>>(new Set())
  let ciele = $state<string[]>(['cs', 'sk'])
  let cesta = $state('')
  let nacitava = $state(false)
  let pridava = $state(false)
  let potvrdit = $state('')

  const chybaModel = $derived(jazykyModelov.filter((j) => ciele.includes(j.kod) && !j.pripraveny))
  const vybrane = $derived(subory.filter((s) => oznacene.has(s.cesta)))
  const mozePrelozit = $derived(
    vybrane.length > 0 && ciele.length > 0 && vybrane.every((s) => !!s.jazyk) && !pridava,
  )

  async function nacitat(cesty: string[]) {
    if (!cesty.length) return
    nacitava = true
    const r = await skus<{ subory: Najdeny[] }>('preklady_nacitaj', cesty)
    nacitava = false
    if (!r) return
    const nove = r.subory.filter((s) => !subory.some((x) => x.cesta === s.cesta))
    subory = [...subory, ...nove]
    const o = new Set(oznacene)
    for (const s of nove) if (!s.chyba) o.add(s.cesta)
    oznacene = o
    if (!r.subory.length) toast('Nenašli sa žiadne videá (MKV, MP4) ani titulky (.srt).', 'chyba')
  }

  async function vybrat(priecinky: boolean) {
    const r = await skus<string[]>('preklady_vybrat', priecinky)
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

  function prepniCiel(kod: string, zapnut: boolean) {
    const s = new Set(ciele)
    if (zapnut) s.add(kod)
    else s.delete(kod)
    ciele = CIELE.map(([k]) => k).filter((k) => s.has(k))
  }

  function nastavStopu(s: Najdeny, index: number) {
    s.stopa = index
    const t = s.titulky.find((x) => x.index === index)
    if (t?.jazyk) s.jazyk = t.jazyk
  }

  async function prelozit() {
    if (!mozePrelozit) return
    pridava = true
    const r = await skus<{ pridane: number; kopie: string[]; chyby: string[] }>(
      'preklady_pridat',
      vybrane.map((s) => ({ cesta: s.cesta, jazyk: s.jazyk, stopa: s.stopa, srt_vedla: s.srt_vedla, priecinok: s.priecinok })),
      ciele,
    )
    pridava = false
    if (!r) return
    if (r.pridane) {
      toast(
        `Do radu prekladov: ${pocet(r.pridane, 'súbor', 'súbory', 'súborov')}.` +
          (r.kopie.length ? ` Z iného disku sa skopírovali (pôvodné ostali): ${r.kopie.join(', ')}.` : ''),
        'ok',
      )
      subory = subory.filter((s) => !oznacene.has(s.cesta))
      oznacene = new Set()
    }
    if (r.chyby.length) toast(`Nepreložia sa: ${r.chyby.join('; ')}`, 'chyba')
  }

  async function zrusit(u: UlohaPrekladu) {
    potvrdit = ''
    if (await skus<boolean>('preklad_uloha_zrusit', u.id))
      toast(
        u.druh ? 'Úloha je zrušená.' : 'Preklad je zrušený. Súbory ostali v priečinku „2 Prekladá sa“.',
        'ok',
      )
  }

  async function vratit(u: UlohaPrekladu) {
    if (await skus<string>('preklady_vratit', u.predosly, u.cesta)) toast('Predošlý preklad sa vráti – je v rade prekladov.', 'ok')
  }

  function nazovJazyka(kod: string): string {
    return jazykyVolby.find(([k]) => k === kod)?.[1] ?? kod.toUpperCase()
  }
</script>

<div class="stranka">
  <header>
    <h1>Titulky a preklad</h1>
    {#if cast === 'dabing'}
      <p class="tlmene">Titulky z českého alebo slovenského dabingu – Kometa prepíše reč priamo v tvojom počítači, bez internetu.</p>
    {:else}
      <p class="tlmene">
        Offline preklad titulkov modelmi IRIS – bez internetu a bez YouTube: z ruštiny do češtiny, slovenčiny a angličtiny
        (slovenčina sa prekladá z celých českých viet). Vyber svoje videá (MKV, MP4), titulky (.srt) alebo celé priečinky –
        Kometa nájde titulky, preloží ich a vloží do videa ako nové stopy.
      </p>
      <div class="priecinky" role="group" aria-label="Priečinok prekladov">
        <Ikona meno="priecinok" velkost={16} />
        <span class="male vyber-text" title={rad?.priecinok}>{rad?.priecinok || app.stav?.preklad?.priecinok}</span>
        <button class="tl tiche male-tl" onclick={() => skus('preklady_priecinok_otvorit', '1')}>1 Na preklad</button>
        <button class="tl tiche male-tl" onclick={() => skus('preklady_priecinok_otvorit', '2')}>2 Prekladá sa</button>
        <button class="tl tiche male-tl" onclick={() => skus('preklady_priecinok_otvorit', '3')}>3 Preložené</button>
      </div>
      <p class="male tlmene">
        Preklady sú pokope: súbory a priečinky sa presunú do „2 Prekladá sa“ (priečinok celý so všetkým obsahom) a po
        preklade do „3 Preložené“, kde ostávajú. Z iného disku sa súbory skopírujú a pôvodné ostanú. Čo čaká na preklad,
        nezoberie žiadne hromadné mazanie ani čistenie frontu – len „Zrušiť preklad“.
      </p>
    {/if}
    {#if cast === 'dabing'}
      <!-- prepis dabingu modely IRIS nepotrebuje -->
    {:else if !zapnuty}
      <div class="upozornenie" role="status">
        <Ikona meno="pozor" velkost={18} />
        <span>Offline preklad je vypnutý.</span>
        <button class="tl" onclick={() => (app.stranka = 'nastavenia')}>Nastavenia → Preklad titulkov</button>
      </div>
    {:else if chybaModel.length}
      <div class="upozornenie" role="status">
        <Ikona meno="pozor" velkost={18} />
        <span>Chýba model IRIS pre {chybaModel.map((j) => j.nazov.toLowerCase()).join(', ')}.</span>
        <button class="tl" onclick={() => (app.stranka = 'nastavenia')}>Stiahnuť v Nastaveniach</button>
      </div>
    {/if}
  </header>

  {#if ulohy.length}
    <section class="plocha krok" aria-labelledby="h-rad">
      <div class="zoznam-hlava">
        <h2 id="h-rad">Rad prekladov</h2>
        {#if skoncene}
          <button class="tl tiche" onclick={() => skus('preklady_vycistit')}>
            <Ikona meno="vycistit" velkost={16} /> Vyčistiť skončené
          </button>
        {/if}
      </div>
      <ul class="ulohy" aria-live="polite">
        {#each ulohy as u (u.id)}
          <li class={u.stav}>
            <div class="uloha-hlava">
              <strong class="vyber-text" title={u.subor}>{u.nazov}</strong>
              <span class="male tlmene">{u.ciele.map((c) => c.toUpperCase()).join(', ')}{u.druh === 'vymena'
                  ? ' · výmena prekladu'
                  : u.druh === 'vratenie'
                    ? ' · návrat predošlého'
                    : u.polozka
                      ? ' · z YouTube'
                      : ''}</span>
              <span class="male stav">{STAVY[u.stav]}</span>
              {#if u.stav === 'hotovo' && u.vysledok}
                <button class="tl ikona" title="Ukázať v priečinku" aria-label="Ukázať {u.nazov} v priečinku"
                  onclick={() => skus('otvorit_subor', u.vysledok)}><Ikona meno="priecinok" velkost={16} /></button>
              {/if}
              {#if ['hotovo', 'zrusene'].includes(u.stav) && u.predosly}
                <button class="tl male-tl" onclick={() => vratit(u)}>Vrátiť predošlý preklad</button>
              {/if}
              {#if u.stav === 'chyba'}
                <button class="tl male-tl" onclick={() => skus('preklad_uloha_znova', u.id)}>Skúsiť znova</button>
              {/if}
              {#if ['caka', 'bezi', 'chyba'].includes(u.stav)}
                {#if potvrdit === u.id}
                  <span class="potvrdenie" role="alertdialog" aria-label="Zrušiť preklad {u.nazov}">
                    <span class="male">{u.druh ? 'Nič ďalšie sa nezmení.' : 'Súbory ostanú v „2 Prekladá sa“.'}</span>
                    <button class="tl male-tl nebezpecne" onclick={() => zrusit(u)}>Áno, zrušiť preklad</button>
                    <button class="tl male-tl tiche" onclick={() => (potvrdit = '')}>Nie</button>
                  </span>
                {:else}
                  <button class="tl male-tl" onclick={() => (potvrdit = u.id)}>Zrušiť preklad</button>
                {/if}
              {/if}
            </div>
            {#if u.stav === 'bezi'}
              <Kometa hodnota={u.podiel ?? null} stav="bezi" popis="Priebeh prekladu" />
            {/if}
            {#if u.text || u.dovod}
              <span class="male tlmene" class:chyba-text={u.stav === 'chyba'}>{u.stav === 'bezi' ? u.text : u.dovod}</span>
            {/if}
          </li>
        {/each}
      </ul>
      {#if rad?.bezi}
        <p class="male tlmene">Prekladá sa po jednom. Rad prežije zatvorenie Komety – po spustení pokračuje.</p>
      {/if}
    </section>
  {/if}

  <div class="casti">
    <Segment
      popis="Čo chceš robiť s titulkami"
      moznosti={[
        { id: 'nove', text: 'Preložiť nové' },
        { id: 'starsie', text: 'Staršie preklady' },
        { id: 'dabing', text: 'Titulky z dabingu' },
      ]}
      bind:hodnota={cast}
    />
  </div>

  {#if cast === 'starsie'}
    <StarsiePreklady />
  {:else if cast === 'dabing'}
    <TitulkyZDabingu />
  {:else}
    <section class="plocha krok" aria-labelledby="h-vyber">
      <h2 id="h-vyber"><span class="cislo">1</span> Vyber videá, titulky alebo priečinky</h2>
      <div class="vyber-suborov">
        <button class="tl" onclick={() => vybrat(false)} disabled={nacitava}>
          <Ikona meno="subor" velkost={16} /> Pridať súbory…
        </button>
        <button class="tl" onclick={() => vybrat(true)} disabled={nacitava}>
          <Ikona meno="priecinok" velkost={16} /> Pridať priečinok…
        </button>
      </div>
      <form class="cesta" onsubmit={nacitatCestu}>
        <label class="skryte" for="preklad-cesta">Cesta k súboru alebo priečinku</label>
        <input id="preklad-cesta" class="pole" bind:value={cesta} placeholder="alebo vlož cestu k súboru či priečinku"
          autocomplete="off" spellcheck="false" />
        <button class="tl" type="submit" disabled={nacitava || !cesta.trim()}>Načítať</button>
      </form>
      {#if nacitava}<p class="male tlmene" role="status">Hľadám titulky…</p>{/if}
      {#if subory.length}
        <div class="zoznam-hlava">
          <span class="male tlmene">{pocet(subory.length, 'súbor', 'súbory', 'súborov')}, označené {vybrane.length}</span>
          <button class="tl tiche" onclick={() => ((subory = []), (oznacene = new Set()))}>
            <Ikona meno="vycistit" velkost={16} /> Vyčistiť zoznam
          </button>
        </div>
        <ul class="subory" aria-label="Súbory na preklad">
          {#each subory as s (s.cesta)}
            <li class:chyba={!!s.chyba}>
              <input type="checkbox" checked={oznacene.has(s.cesta)} disabled={!!s.chyba} onchange={() => prepni(s.cesta)}
                aria-label="Preložiť {s.meno}" />
              <div class="subor-text">
                <div class="subor-nazov">
                  <strong class="vyber-text" title={s.cesta}>{s.meno}</strong>
                  {#if s.priecinok}<span class="male tlmene">priečinok sa presunie celý</span>{/if}
                  {#if s.na_preklad}<span class="male tlmene">z „1 Na preklad“</span>{/if}
                </div>
                {#if s.chyba}
                  <span class="male chyba-text">{s.chyba}</span>
                {:else}
                  <span class="male tlmene volby-suboru">
                    {#if s.titulky.length > 1}
                      <label>
                        Titulky
                        <select class="vyber maly" value={s.stopa} onchange={(e) => nastavStopu(s, +(e.currentTarget as HTMLSelectElement).value)}
                          aria-label="Titulky na preklad – {s.meno}">
                          {#each s.titulky as t (t.index)}
                            <option value={t.index}>{t.jazyk ? nazovJazyka(t.jazyk) : 'bez jazyka'}{t.nazov ? ` – ${t.nazov}` : ''}</option>
                          {/each}
                        </select>
                      </label>
                    {:else if s.srt_vedla}
                      <span>titulky vedľa videa (.srt)</span>
                    {:else if s.druh === 'titulky'}
                      <span>titulky .srt</span>
                    {:else}
                      <span>titulky vo videu</span>
                    {/if}
                    <label>
                      Jazyk titulkov
                      <select class="vyber maly" bind:value={s.jazyk} aria-label="Jazyk titulkov – {s.meno}">
                        {#if !s.jazyk}<option value="">vyber…</option>{/if}
                        {#each jazykyVolby as [k, n] (k)}<option value={k}>{n}</option>{/each}
                      </select>
                    </label>
                  </span>
                {/if}
              </div>
            </li>
          {/each}
        </ul>
      {/if}
    </section>

    <section class="plocha krok" aria-labelledby="h-ciele">
      <h2 id="h-ciele"><span class="cislo">2</span> Do ktorých jazykov</h2>
      <div class="ciele" role="group" aria-label="Jazyky prekladu">
        {#each CIELE as [kod, text] (kod)}
          <label class="volba">
            <input type="checkbox" checked={ciele.includes(kod)}
              onchange={(e) => prepniCiel(kod, (e.currentTarget as HTMLInputElement).checked)} />
            {text}
          </label>
        {/each}
      </div>
      <div class="pata">
        <span class="male tlmene">
          Titulky sa vložia do videa ako stopy „… – strojový preklad IRIS“; kapitoly, obrázok a ostatné stopy ostanú. Súbor,
          v ktorom je niečo, čo Kometa nevie preniesť (napr. DTS alebo PGS), dostane preklad vedľa ako .srt.
        </span>
        <button class="tl hlavne" disabled={!mozePrelozit} onclick={prelozit}>
          <Ikona meno="jazyky" velkost={16} />
          {vybrane.length ? `Preložiť ${pocet(vybrane.length, 'súbor', 'súbory', 'súborov')}` : 'Preložiť'}
        </button>
      </div>
    </section>
  {/if}
</div>

<style>
  .stranka {
    max-width: 1000px;
    padding: var(--s8) var(--s8) var(--s10);
  }
  header p {
    margin-top: var(--s1);
    max-width: 75ch;
  }
  .priecinky {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2);
    margin-top: var(--s3);
    padding: var(--s2) var(--s3);
    border-radius: var(--r-ctl);
    background: var(--sunken);
  }
  .priecinky .vyber-text {
    flex: 1;
    min-width: 200px;
  }
  .upozornenie {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2) var(--s3);
    margin-top: var(--s4);
    padding: var(--s3) var(--s4);
    border-radius: var(--r-ctl);
    background: var(--warn-soft);
  }
  .casti {
    margin-top: var(--s5);
  }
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
  .cesta,
  .ciele {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2) var(--s4);
  }
  .cesta .pole {
    flex: 1;
    min-width: 240px;
  }
  .volba {
    display: inline-flex;
    align-items: center;
    gap: var(--s2);
    cursor: pointer;
  }
  .zoznam-hlava,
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
  .subory,
  .ulohy {
    display: grid;
    gap: 2px;
    max-height: 480px;
    overflow: auto;
    list-style: none;
    padding: 0;
    margin: 0;
  }
  .subory > li {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: var(--s3);
    align-items: start;
    padding: var(--s2) var(--s3);
    border-radius: var(--r-ctl);
  }
  .subory > li:hover {
    background: var(--sunken);
  }
  .subory > li.chyba {
    opacity: 0.75;
  }
  .subory > li > input {
    margin-top: 3px;
  }
  .subor-text {
    display: grid;
    gap: 2px;
    min-width: 0;
  }
  .subor-nazov {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: 0 var(--s2);
    min-width: 0;
  }
  .volby-suboru {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s1) var(--s3);
  }
  .volby-suboru label {
    display: inline-flex;
    align-items: center;
    gap: var(--s1);
  }
  .chyba-text {
    color: var(--err);
  }
  .ulohy > li {
    display: grid;
    gap: var(--s1);
    padding: var(--s2) var(--s3);
    border-radius: var(--r-ctl);
  }
  .uloha-hlava {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2);
    min-width: 0;
  }
  .uloha-hlava strong {
    flex: 1;
    min-width: 0;
  }
  .ulohy li.hotovo .stav {
    color: var(--ok);
  }
  .ulohy li.chyba .stav {
    color: var(--err);
  }
  .potvrdenie {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2);
  }
  .male-tl {
    height: 28px;
    padding: 0 var(--s3);
  }
</style>
