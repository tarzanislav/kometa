<script lang="ts">
  import { onMount } from 'svelte'
  import { app, skus, toast } from '../lib/app.svelte'
  import { dlzka, pocet, velkost, zostava } from '../lib/format'
  import type { SuborKonverzie, UlohaKonverzie } from '../lib/typy'
  import Ikona from '../components/Ikona.svelte'
  import Kometa from '../components/Kometa.svelte'

  interface Info {
    ffmpeg: boolean
    ffmpeg_doinstalovatelny: boolean
    akcelerator: string | null
    graficka: boolean | null
  }
  interface Nacitane {
    ffmpeg: boolean
    subory: SuborKonverzie[]
  }

  const PROFILY = [
    {
      id: 'tv',
      nazov: 'Pre TV a mobil',
      format: 'MP4 · H.264 + AAC',
      popis: 'Prehrá takmer každé zariadenie. Obraz AV1, VP9, HEVC či 10-bit sa prekóduje, H.264 sa len skopíruje.',
    },
    {
      id: 'zvuk',
      nazov: 'Len zvuk na AAC',
      format: 'obraz bez zmeny',
      popis: 'Najrýchlejšie: Opus, Vorbis, FLAC, DTS sa prevedú na AAC, obraz sa len skopíruje. MKV ostane MKV.',
    },
    {
      id: 'hevc',
      nazov: 'Menší súbor',
      format: 'HEVC (H.265) + AAC',
      popis: 'Obraz sa prekóduje do HEVC – pri rovnakej kvalite menší súbor. Trvá dlhšie ako ostatné.',
    },
  ] as const

  // voľby si okno pamätá
  const ULOZENE = 'kometa-konverzia'
  const predvolene = { profil: 'tv', kvalita: 'vysoka', akceleracia: 'auto', kam: 'vedla', do_kosa: false, podpriecinky: true }
  const zac = (() => {
    try {
      return { ...predvolene, ...JSON.parse(localStorage.getItem(ULOZENE) || '{}') }
    } catch {
      return predvolene
    }
  })()
  let profil = $state<string>(zac.profil)
  let kvalita = $state<string>(zac.kvalita)
  let akceleracia = $state<string>(zac.akceleracia)
  let kam = $state<string>(zac.kam)
  let doKosa = $state<boolean>(zac.do_kosa)
  let podpriecinky = $state<boolean>(zac.podpriecinky)
  const volby = $derived({ profil, kvalita, akceleracia, kam, do_kosa: doKosa })
  $effect(() => {
    try {
      localStorage.setItem(ULOZENE, JSON.stringify({ ...volby, podpriecinky }))
    } catch {
      /* bez pamäte */
    }
  })

  let info = $state<Info | null>(null)
  let subory = $state<SuborKonverzie[]>([])
  let oznacene = $state<Set<string>>(new Set())
  let nacitava = $state(false)
  let cesta = $state('')

  const ulohy = $derived<UlohaKonverzie[]>(app.stav?.konverzia?.ulohy ?? [])
  const akcelerator = $derived(app.stav?.konverzia?.akcelerator ?? info?.akcelerator ?? null)
  const vybrane = $derived(subory.filter((s) => oznacene.has(s.cesta) && !s.chyba && !s.netreba))
  const sObrazom = $derived(vybrane.filter((s) => s.prekodovat_obraz).length)
  const bezi = $derived(ulohy.some((u) => u.stav === 'caka' || u.stav === 'bezi'))
  const skoncene = $derived(ulohy.filter((u) => !['caka', 'bezi'].includes(u.stav)).length)

  async function nacitatInfo() {
    info = (await skus<Info>('konverzia_info')) ?? info
  }

  onMount(() => {
    nacitatInfo()
    // FFmpeg sa môže práve inštalovať a grafická karta sa zisťuje na pozadí
    const t = window.setInterval(() => {
      if (!info?.ffmpeg || info?.akcelerator == null) nacitatInfo()
    }, 3000)
    return () => clearInterval(t)
  })

  function pridajDoZoznamu(nove: SuborKonverzie[]) {
    const mapa = new Map(subory.map((s) => [s.cesta, s]))
    const ozn = new Set(oznacene)
    for (const s of nove) {
      if (!mapa.has(s.cesta) && !s.chyba && !s.netreba) ozn.add(s.cesta)
      mapa.set(s.cesta, s)
    }
    subory = [...mapa.values()]
    oznacene = ozn
  }

  async function nacitat(cesty: string[]) {
    if (!cesty.length) return
    nacitava = true
    const r = await skus<Nacitane>('konverzia_nacitaj', cesty, podpriecinky, volby)
    nacitava = false
    if (!r) return
    if (!r.ffmpeg) {
      toast('Na konverziu treba FFmpeg – doinštaluj ho tlačidlom hore.', 'chyba')
      return
    }
    if (!r.subory.length) {
      toast('Nenašiel som žiadne video ani zvuk.', 'info')
      return
    }
    pridajDoZoznamu(r.subory)
  }

  async function vybrat(priecinky: boolean) {
    const r = await skus<string[]>('konverzia_vybrat', priecinky)
    if (r?.length) await nacitat(r)
  }

  async function nacitatCestu(e: SubmitEvent) {
    e.preventDefault()
    const c = cesta.trim()
    if (!c) return
    await nacitat([c])
    cesta = ''
  }

  // zmena profilu: nový plán pre načítané súbory
  let poslednyProfil: string = zac.profil
  $effect(() => {
    const p = profil
    if (p === poslednyProfil || !subory.length) {
      poslednyProfil = p
      return
    }
    poslednyProfil = p
    const zoznam = subory.filter((s) => !s.chyba).map((s) => ({ cesta: s.cesta, koren: s.koren }))
    skus<Nacitane>('konverzia_plan', zoznam, { ...volby, profil: p }).then((r) => {
      if (!r?.subory) return
      const ozn = new Set(oznacene)
      for (const s of r.subory) if (s.netreba) ozn.delete(s.cesta)
      pridajDoZoznamu(r.subory)
      oznacene = ozn
    })
  })

  function prepni(c: string) {
    const s = new Set(oznacene)
    if (s.has(c)) s.delete(c)
    else s.add(c)
    oznacene = s
  }

  const ziadne = $derived(subory.filter((s) => !s.chyba && !s.netreba))
  function oznacitVsetky(ano: boolean) {
    oznacene = new Set(ano ? ziadne.map((s) => s.cesta) : [])
  }

  function vycistitZoznam() {
    subory = []
    oznacene = new Set()
  }

  async function konvertovat() {
    if (!vybrane.length) return
    const n = await skus<number>(
      'konverzia_spustit',
      vybrane.map((s) => ({ cesta: s.cesta, koren: s.koren })),
      volby,
    )
    if (n == null) return
    toast(n ? `Konverzia: ${pocet(n, 'súbor', 'súbory', 'súborov')} v poradí.` : 'Tieto súbory sa už konvertujú.', 'ok')
    const prec = new Set(vybrane.map((s) => s.cesta))
    subory = subory.filter((s) => !prec.has(s.cesta))
    oznacene = new Set([...oznacene].filter((c) => !prec.has(c)))
  }

  async function doinstalovat() {
    await skus('doinstalovat_ffmpeg')
    toast('Inštalujem FFmpeg – priebeh je v Nastaveniach, o chvíľu bude konverzia pripravená.', 'info')
  }

  const STAVY: Record<UlohaKonverzie['stav'], string> = {
    caka: 'Čaká',
    bezi: 'Konvertuje sa',
    hotovo: 'Hotovo',
    preskocene: 'Netreba',
    chyba: 'Nepodarilo sa',
    zrusene: 'Zrušené',
  }
  const kometaStav = (u: UlohaKonverzie) =>
    u.stav === 'bezi' ? 'bezi' : u.stav === 'hotovo' ? 'hotovo' : u.stav === 'chyba' ? 'chyba' : 'caka'
  const nasobok = (r: number | null) =>
    r ? `${r.toLocaleString('sk-SK', { maximumFractionDigits: r < 10 ? 1 : 0 })}× rýchlejšie ako prehrávanie` : ''
</script>

<div class="stranka">
  <header>
    <h1>Konverzia</h1>
    <p class="tlmene">
      Prevedie videá a zvuk do formátu, ktorý prehrá tvoj televízor, mobil či strihový program – jeden súbor aj celé
      série v podpriečinkoch. Prekóduje sa len to, čo treba (ostatné sa skopíruje bez zmeny) a obraz kóduje grafická
      karta, ak ju máš.
    </p>
    {#if info && !info.ffmpeg}
      <div class="upozornenie" role="status">
        <Ikona meno="pozor" velkost={18} />
        <span>Na konverziu treba FFmpeg.</span>
        {#if info.ffmpeg_doinstalovatelny}
          <button class="tl hlavne" onclick={doinstalovat}>Doinštalovať FFmpeg</button>
        {:else}
          <span class="tlmene">V macOS ho nainštaluj cez Homebrew: <code>brew install ffmpeg</code></span>
        {/if}
      </div>
    {:else if info}
      <p class="male akcelerator">
        <Ikona meno="film" velkost={16} />
        {#if akcelerator == null}
          Zisťujem, či obraz môže kódovať grafická karta…
        {:else if akceleracia === 'procesor'}
          Obraz bude kódovať procesor (zvolené nižšie).
        {:else if info.graficka || (akcelerator && akcelerator !== 'procesor')}
          Obraz bude kódovať <strong>{akcelerator}</strong> – niekoľkokrát rýchlejšie ako procesor.
        {:else}
          Obraz bude kódovať procesor (grafickú kartu na kódovanie Kometa nenašla).
        {/if}
      </p>
    {/if}
  </header>

  {#if ulohy.length}
    <section class="plocha krok" aria-labelledby="h-priebeh">
      <div class="zoznam-hlava">
        <h2 id="h-priebeh">Priebeh konverzie</h2>
        {#if skoncene}
          <button class="tl tiche" onclick={() => skus('konverzia_vycistit')}>
            <Ikona meno="vycistit" velkost={16} /> Vyčistiť skončené
          </button>
        {/if}
      </div>
      <ul class="ulohy" aria-live="polite">
        {#each ulohy as u (u.id)}
          <li class={u.stav}>
            <div class="uloha-hlava">
              <strong class="vyber-text" title={u.zdroj}>{u.nazov}</strong>
              <span class="male stav">{STAVY[u.stav]}</span>
              {#if u.stav === 'caka' || u.stav === 'bezi'}
                <button class="tl ikona" title="Zrušiť" aria-label="Zrušiť konverziu {u.nazov}"
                  onclick={() => skus('konverzia_zrusit', [u.id])}><Ikona meno="zavriet" velkost={16} /></button>
              {:else if u.stav === 'hotovo' && u.ciel}
                <button class="tl ikona" title="Ukázať v priečinku" aria-label="Ukázať {u.nazov} v priečinku"
                  onclick={() => skus('otvorit_subor', u.ciel)}><Ikona meno="priecinok" velkost={16} /></button>
              {/if}
            </div>
            {#if u.stav === 'bezi' || u.stav === 'hotovo'}
              <Kometa hodnota={u.stav === 'hotovo' ? 1 : u.podiel || null} stav={kometaStav(u)} popis="Priebeh konverzie" />
            {/if}
            <span class="male tlmene cisla">
              {#if u.stav === 'bezi'}
                {[
                  u.text,
                  u.podiel ? `${Math.round(u.podiel * 100)} %` : '',
                  nasobok(u.rychlost),
                  u.zostava != null ? `zostáva ${zostava(u.zostava)}` : '',
                  u.kodovac,
                ]
                  .filter(Boolean)
                  .join(' · ')}
              {:else if u.stav === 'hotovo'}
                {u.ciel?.split(/[\\/]/).pop()} – {u.text}.
                {velkost(u.velkost_pred)} → {velkost(u.velkost_po)}{u.trvalo ? `, za ${zostava(u.trvalo)}` : ''}
              {:else}
                {u.text}
              {/if}
            </span>
          </li>
        {/each}
      </ul>
      {#if bezi}
        <p class="male tlmene">Súbory sa konvertujú po jednom. Kometa môže byť popri tom zatvorená len v okne – kým beží, nechaj ju zapnutú.</p>
      {/if}
    </section>
  {/if}

  <section class="plocha krok" aria-labelledby="h-subory">
    <h2 id="h-subory"><span class="cislo">1</span> Vyber súbory</h2>
    <div class="vyber-suborov">
      <button class="tl" onclick={() => vybrat(false)} disabled={nacitava}>
        <Ikona meno="subor" velkost={16} /> Pridať súbory…
      </button>
      <button class="tl" onclick={() => vybrat(true)} disabled={nacitava}>
        <Ikona meno="priecinok" velkost={16} /> Pridať priečinok…
      </button>
      <label class="volba">
        <input type="checkbox" bind:checked={podpriecinky} /> aj podpriečinky
      </label>
    </div>
    <form class="cesta" onsubmit={nacitatCestu}>
      <label class="skryte" for="konverzia-cesta">Cesta k súboru alebo priečinku</label>
      <input
        id="konverzia-cesta"
        class="pole"
        bind:value={cesta}
        placeholder="alebo vlož cestu k súboru či priečinku"
        autocomplete="off"
        spellcheck="false"
      />
      <button class="tl" type="submit" disabled={nacitava || !cesta.trim()}>Načítať</button>
    </form>

    {#if nacitava}
      <p class="male tlmene" role="status">Čítam súbory…</p>
    {/if}

    {#if subory.length}
      <div class="zoznam-hlava">
        <span class="male tlmene">
          {pocet(subory.length, 'súbor', 'súbory', 'súborov')}, označené {vybrane.length}
        </span>
        <span class="akcie">
          <button class="tl tiche" onclick={() => oznacitVsetky(true)}>Označiť všetky</button>
          <button class="tl tiche" onclick={() => oznacitVsetky(false)}>Zrušiť výber</button>
          <button class="tl tiche" onclick={vycistitZoznam}><Ikona meno="vycistit" velkost={16} /> Vyčistiť zoznam</button>
        </span>
      </div>
      <ul class="subory" aria-label="Súbory na konverziu">
        {#each subory as s (s.cesta)}
          <li class:netreba={s.netreba} class:chyba={!!s.chyba}>
            <input
              type="checkbox"
              checked={oznacene.has(s.cesta)}
              disabled={!!s.chyba || s.netreba}
              onchange={() => prepni(s.cesta)}
              aria-label="Konvertovať {s.nazov}"
            />
            <div class="subor-text">
              <div class="subor-nazov">
                <strong class="vyber-text" title={s.cesta}>{s.nazov}</strong>
                {#if s.priecinok}<span class="male tlmene vyber-text">{s.priecinok}</span>{/if}
              </div>
              {#if s.chyba}
                <span class="male chyba-text">{s.chyba}</span>
              {:else}
                <span class="male tlmene">
                  {[dlzka(s.trvanie), velkost(s.velkost), ...(s.obraz ?? []), ...(s.zvuk ?? [])].filter(Boolean).join(' · ')}
                </span>
                {#if s.netreba}
                  <span class="male">Už vyhovuje – nie je čo konvertovať.</span>
                {:else}
                  <details>
                    <summary class="male">
                      {s.prekodovat_obraz
                        ? 'Prekóduje sa obraz'
                        : s.obraz?.length
                          ? 'Rýchle – obraz sa len skopíruje'
                          : 'Rýchle – len zvuk'}
                      → {s.ciel}
                    </summary>
                    <ul class="plan male">
                      {#each s.plan ?? [] as r, i (i)}<li>{r}</li>{/each}
                    </ul>
                  </details>
                {/if}
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    {/if}
  </section>

  <section class="plocha krok" aria-labelledby="h-ciel">
    <h2 id="h-ciel"><span class="cislo">2</span> Na čo konvertovať</h2>
    <div class="profily" role="radiogroup" aria-labelledby="h-ciel">
      {#each PROFILY as p (p.id)}
        <label class="profil" class:aktivny={profil === p.id}>
          <input type="radio" name="profil" value={p.id} bind:group={profil} />
          <strong>{p.nazov}</strong>
          <span class="male format">{p.format}</span>
          <span class="male tlmene">{p.popis}</span>
        </label>
      {/each}
    </div>
    <div class="volby">
      <label>
        <span class="male">Kvalita obrazu</span>
        <select class="vyber" bind:value={kvalita}>
          <option value="vysoka">Vysoká – na nerozoznanie od originálu</option>
          <option value="vyrovnana">Vyrovnaná</option>
          <option value="mensia">Menší súbor</option>
        </select>
      </label>
      <label>
        <span class="male">Obraz kódovať</span>
        <select class="vyber" bind:value={akceleracia}>
          <option value="auto">Grafickou kartou, ak je (rýchle)</option>
          <option value="procesor">Len procesorom</option>
        </select>
      </label>
      <label>
        <span class="male">Uložiť</span>
        <select class="vyber" bind:value={kam}>
          <option value="vedla">Vedľa originálu</option>
          <option value="priecinok">Do priečinka KONVERZIA (v priečinku na sťahovanie)</option>
        </select>
      </label>
    </div>
    <label class="volba">
      <input type="checkbox" bind:checked={doKosa} />
      Originál po úspešnej konverzii dať do Koša (výsledok sa najprv skontroluje)
    </label>
    <div class="pata">
      <p class="male tlmene">
        {#if vybrane.length}
          {pocet(vybrane.length, 'súbor', 'súbory', 'súborov')}{sObrazom
            ? ` – obraz sa prekóduje pri ${sObrazom}, ostatné sú rýchle`
            : ' – všetky rýchle, obraz sa len skopíruje'}.
        {:else}
          Najprv vyber súbory.
        {/if}
      </p>
      <button class="tl hlavne velke" onclick={konvertovat} disabled={!vybrane.length || !info?.ffmpeg}>
        <Ikona meno="konverzia" velkost={18} /> Konvertovať{vybrane.length ? ` (${vybrane.length})` : ''}
      </button>
    </div>
  </section>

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
  .akcelerator {
    display: flex;
    align-items: center;
    gap: var(--s2);
    margin-top: var(--s3);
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
  .cesta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2);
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
  .zoznam-hlava {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s2);
  }
  .akcie {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s1);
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
  .subory li {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: var(--s3);
    align-items: start;
    padding: var(--s2) var(--s3);
    border-radius: var(--r-ctl);
  }
  .subory li:hover {
    background: var(--sunken);
  }
  .subory li.netreba,
  .subory li.chyba {
    opacity: 0.75;
  }
  .subory input {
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
  .chyba-text {
    color: var(--err);
  }
  details summary {
    cursor: pointer;
    color: var(--accent-ink);
  }
  .plan {
    margin: var(--s1) 0 0;
    padding-left: var(--s5);
  }
  .profily {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(220px, 1fr));
    gap: var(--s2);
  }
  .profil {
    display: grid;
    gap: 2px;
    align-content: start;
    padding: var(--s3) var(--s4);
    border: 1px solid var(--line);
    border-radius: var(--r-ctl);
    cursor: pointer;
  }
  .profil input {
    position: absolute;
    opacity: 0;
    pointer-events: none;
  }
  .profil.aktivny {
    border-color: var(--accent);
    box-shadow: inset 0 0 0 1px var(--accent);
  }
  .profil:has(input:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  .profil .format {
    color: var(--accent-ink);
    font-weight: 600;
  }
  .volby {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
    gap: var(--s3);
  }
  .volby label {
    display: grid;
    gap: var(--s1);
  }
  .pata {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s3);
  }
  .ulohy li {
    display: grid;
    gap: var(--s1);
    padding: var(--s2) var(--s3);
    border-radius: var(--r-ctl);
  }
  .uloha-hlava {
    display: flex;
    align-items: center;
    gap: var(--s2);
    min-width: 0;
  }
  .uloha-hlava strong {
    flex: 1;
    min-width: 0;
  }
  .ulohy li.chyba .stav {
    color: var(--err);
  }
  .ulohy li.hotovo .stav {
    color: var(--accent-ink);
  }
</style>
