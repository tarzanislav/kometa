<script lang="ts">
  import { onMount, untrack } from 'svelte'
  import { app, skus, toast } from '../lib/app.svelte'
  import { dlzka, lufs, pocet, velkost, zostava } from '../lib/format'
  import type { HlasitostStopy, SuborKonverzie, UlohaKonverzie } from '../lib/typy'
  import Ikona from '../components/Ikona.svelte'
  import Kometa from '../components/Kometa.svelte'

  interface Info {
    ffmpeg: boolean
    /** priečinok pre konverzie (oddelený od stiahnutých súborov) */
    priecinok: string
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
    {
      id: 'hlasitost',
      nazov: 'Len hlasitosť',
      format: 'obraz aj formát bez zmeny',
      popis: 'Upraví sa len hlasitosť zvuku. Obraz, titulky aj kodeky ostanú – MKV ostane MKV, MP4 ostane MP4.',
    },
  ] as const

  const CIELE = [
    {
      id: 'vypnuta',
      nazov: 'Bez zmeny',
      format: 'hlasitosť ostane',
      popis: 'Hlasitosť sa nemení – zvuk sa upraví len tak, ako žiada zvolený profil.',
    },
    {
      id: '-16',
      nazov: 'TV a mobil',
      format: '−16 LUFS',
      popis: 'Odporúčané. Hlasnejšie, dobre počuť aj z televízora, mobilu či notebooku – podobne hrajú streamovacie služby.',
    },
    {
      id: '-23',
      nazov: 'Ako vysielanie',
      format: '−23 LUFS · EBU R128',
      popis: 'Norma európskej televízie s väčšou dynamikou – na domáce kino a zosilňovač. V mobile môže byť tiché.',
    },
    {
      id: 'vlastna',
      nazov: 'Vlastná',
      format: 'od −31 do −9 LUFS',
      popis: 'Pre pokročilých, napríklad −14 LUFS ako YouTube a Spotify.',
    },
  ] as const

  // voľby si okno pamätá
  const ULOZENE = 'kometa-konverzia'
  const predvolene = {
    profil: 'tv',
    kvalita: 'vysoka',
    akceleracia: 'auto',
    kam: 'priecinok',
    do_kosa: false,
    podpriecinky: true,
    ciel: 'vypnuta',
    vlastna: -18,
    noc: '',
    seria: 'zvlast',
  }
  const zac = (() => {
    try {
      const ulozene = JSON.parse(localStorage.getItem(ULOZENE) || '{}')
      // od 2.0.6 sa konverzie ukladajú predvolene do vlastného priečinka – staré „vedľa originálu“
      // bola len predvolená hodnota, nie voľba
      if (!ulozene.verzia) delete ulozene.kam
      return { ...predvolene, ...ulozene }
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
  let ciel = $state<string>(zac.ciel)
  let vlastna = $state<number>(zac.vlastna)
  let noc = $state<string>(zac.noc)
  let seria = $state<string>(zac.seria)
  // profil „Len hlasitosť“ bez cieľa nedáva zmysel – zvolí sa TV a mobil
  $effect(() => {
    if (profil === 'hlasitost' && ciel === 'vypnuta') ciel = '-16'
  })
  /** cieľová hlasitosť v LUFS, alebo null – hlasitosť sa nemení */
  const cielLufs = $derived<number | null>(
    ciel === 'vypnuta'
      ? null
      : ciel === 'vlastna'
        ? Math.min(-9, Math.max(-31, Number.isFinite(vlastna) ? vlastna : -18))
        : Number(ciel),
  )
  const hlasitostZapnuta = $derived(cielLufs != null)
  const volby = $derived({
    profil,
    kvalita,
    akceleracia,
    kam,
    do_kosa: doKosa,
    hlasitost: cielLufs,
    noc: hlasitostZapnuta ? noc : '',
    seria,
  })
  $effect(() => {
    try {
      localStorage.setItem(
        ULOZENE,
        JSON.stringify({
          verzia: 2,
          profil,
          kvalita,
          akceleracia,
          kam,
          do_kosa: doKosa,
          podpriecinky,
          ciel,
          vlastna,
          noc,
          seria,
        }),
      )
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
    const kluc = klucPlanu()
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
    // voľby sa zmenili počas načítania – plán podľa nových
    if (klucPlanu() !== kluc) preplanuj()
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

  // zmena profilu, cieľovej hlasitosti alebo miesta uloženia: nový plán pre načítané súbory
  const klucPlanu = () => `${profil}|${cielLufs}|${kam}|${info?.priecinok ?? ''}`
  let poradiePlanu = 0
  function preplanuj() {
    const zoznam = subory.filter((s) => !s.chyba).map((s) => ({ cesta: s.cesta, koren: s.koren }))
    if (!zoznam.length) return
    const poradie = ++poradiePlanu
    skus<Nacitane>('konverzia_plan', zoznam, volby).then((r) => {
      // neskorá odpoveď na staršie voľby sa zahodí
      if (!r?.subory || poradie !== poradiePlanu) return
      const ozn = new Set(oznacene)
      for (const s of r.subory) if (s.netreba) ozn.delete(s.cesta)
      pridajDoZoznamu(r.subory)
      oznacene = ozn
    })
  }
  let poslednyPlan = ''
  $effect(() => {
    const kluc = klucPlanu()
    const prvy = poslednyPlan === ''
    if (kluc === poslednyPlan) return
    poslednyPlan = kluc
    if (!prvy) untrack(preplanuj)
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

  async function zmenitPriecinok() {
    const p = await skus<string>('konverzia_priecinok_vybrat')
    if (p && info) info = { ...info, priecinok: p }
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
  function popisHlasitosti(h: HlasitostStopy): string {
    if (h.bez_zmeny === 'ticho') return `${h.nazov}: takmer ticho – bez zmeny`
    if (h.bez_zmeny) return `${h.nazov}: ${lufs(h.pred)} LUFS – už sedí, bez zmeny`
    const casti = [`${h.nazov}: ${lufs(h.pred)} → ${lufs(h.po)} LUFS`]
    if (h.spicka != null) casti.push(`špičky ${lufs(h.spicka)} dBTP`)
    if (h.obmedzenie > 0) casti.push(`obmedzovač ubral najhlasnejším miestam ${lufs(h.obmedzenie)} dB`)
    if (h.znizeny) casti.push('cieľ mierne znížený, aby sa zvuk neskreslil')
    return casti.join(' · ')
  }
  const nasobok = (r: number | null) =>
    r ? `${r.toLocaleString('sk-SK', { maximumFractionDigits: r < 10 ? 1 : 0 })}× rýchlejšie ako prehrávanie` : ''
</script>

<div class="stranka">
  <header>
    <h1>Konverzia videa</h1>
    <p class="tlmene">
      Prevedie videá do formátu, ktorý prehrá tvoj televízor, mobil či strihový program – jeden súbor aj celé
      série v podpriečinkoch. Prekóduje sa len to, čo treba (ostatné sa skopíruje bez zmeny) a obraz kóduje grafická
      karta, ak ju máš. Vie aj zjednotiť hlasitosť zvuku podľa normy EBU R128 – bez prekódovania obrazu.
    </p>
    <p class="male tlmene">
      Hudbu (MP3, FLAC, Opus…) so značkami, obalom a ReplayGain prevedieš v karte
      <button class="tl tiche odkaz" onclick={() => (app.stranka = 'zvuk')}>Konverzia zvuku</button>.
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
            {#if (u.stav === 'hotovo' || u.stav === 'preskocene') && u.hlasitost?.length}
              <ul class="hlasitost-stop male tlmene" aria-label="Hlasitosť stôp {u.nazov}">
                {#each u.hlasitost as h (h.nazov)}<li>{popisHlasitosti(h)}</li>{/each}
              </ul>
            {/if}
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
                        ? s.hlasitost
                          ? 'Prekóduje sa obraz, upraví sa hlasitosť'
                          : 'Prekóduje sa obraz'
                        : s.hlasitost
                          ? s.obraz?.length
                            ? 'Upraví sa hlasitosť – obraz sa len skopíruje'
                            : 'Upraví sa hlasitosť zvuku'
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
          <option value="priecinok">Do priečinka pre konverzie</option>
          <option value="vedla">Vedľa originálu</option>
        </select>
      </label>
    </div>
    {#if kam === 'priecinok' && info?.priecinok}
      <div class="priecinok-konverzie">
        <Ikona meno="priecinok" velkost={18} />
        <p class="male">
          Konverzie sa ukladajú do <strong class="vyber-text" title={info.priecinok}>{info.priecinok}</strong>
          <span class="tlmene">– oddelene od stiahnutých súborov, s rovnakou štruktúrou priečinkov ako zdroj (napríklad
            Seriál/S01/E01.mkv).</span>
        </p>
        <span class="akcie">
          <button class="tl tiche" onclick={zmenitPriecinok}>Zmeniť…</button>
          <button class="tl tiche" onclick={() => skus('konverzia_priecinok_otvorit')}>Otvoriť</button>
        </span>
      </div>
    {/if}
    <label class="volba">
      <input type="checkbox" bind:checked={doKosa} />
      Originál po úspešnej konverzii dať do Koša (výsledok sa najprv skontroluje)
    </label>
  </section>

  <section class="plocha krok" aria-labelledby="h-hlasitost">
    <h2 id="h-hlasitost"><span class="cislo">3</span> Hlasitosť zvuku</h2>
    <p class="male tlmene uvod">
      Vyrovná tiché dialógy, hlasné efekty aj rozdiely medzi dielmi. Zvuk sa najprv celý zmeria podľa normy EBU R128
      a potom presne upraví – obraz sa kvôli tomu nikdy neprekóduje.
    </p>
    <div class="profily" role="radiogroup" aria-label="Cieľová hlasitosť">
      {#each CIELE as c (c.id)}
        <label class="profil" class:aktivny={ciel === c.id}>
          <input
            type="radio"
            name="hlasitost"
            value={c.id}
            bind:group={ciel}
            disabled={c.id === 'vypnuta' && profil === 'hlasitost'}
          />
          <strong>{c.nazov}</strong>
          <span class="male format">{c.format}</span>
          <span class="male tlmene">{c.popis}</span>
        </label>
      {/each}
    </div>
    <div class="volby">
      {#if ciel === 'vlastna'}
        <label>
          <span class="male">Vlastná hlasitosť (LUFS)</span>
          <input
            class="pole"
            type="number"
            min="-31"
            max="-9"
            step="0.5"
            value={vlastna}
            onchange={(e) => (vlastna = Number((e.currentTarget as HTMLInputElement).value))}
          />
        </label>
      {/if}
      <label>
        <span class="male">Zjemnenie dynamiky (nočné pozeranie)</span>
        <select class="vyber" bind:value={noc} disabled={!hlasitostZapnuta}>
          <option value="">Vypnuté – dynamika ostane ako v origináli</option>
          <option value="mierne">Mierne – na večer</option>
          <option value="silne">Silné – na noc, výbuchy nebudia</option>
        </select>
      </label>
      <label>
        <span class="male">Viac súborov naraz</span>
        <select class="vyber" bind:value={seria} disabled={!hlasitostZapnuta}>
          <option value="zvlast">Každý diel zvlášť – všetky rovnako hlasné</option>
          <option value="spolu">Celý výber spolu – ako album, rozdiely ostanú</option>
        </select>
      </label>
    </div>
    <details class="vysvetlenie">
      <summary class="male">Čo ktorá voľba robí</summary>
      <dl class="male">
        <dt>LUFS a EBU R128</dt>
        <dd>
          LUFS meria hlasitosť tak, ako ju vníma ucho – nie podľa najvyšších špičiek. EBU R128 je európska norma: meria
          sa priemerná hlasitosť celého filmu, ticho a pauzy sa nepočítajú.
        </dd>
        <dt>Dva prechody</dt>
        <dd>
          Najprv sa zmeria celá stopa – hlasitosť, rozsah medzi tichými a hlasnými miestami a skutočné špičky. Potom sa
          zvuk zosilní či zoslabí presne o rozdiel k cieľu. Úprava „za pochodu“ by musela hádať a hlasitosť by sa
          počas filmu menila.
        </dd>
        <dt>Špičky −1 dBTP</dt>
        <dd>
          Strop pre skutočné špičky (aj medzi vzorkami) s rezervou na kódovanie do AAC či AC-3, aby zvuk nechrapčal.
          Keď by zosilnený zvuk strop prerazil, obmedzovač stiahne len najhlasnejšie okamihy – výstrely, výbuchy;
          dialógy ostanú nedotknuté. Ak by musel ubrať priveľa, Kometa cieľ radšej mierne zníži a povie to.
        </dd>
        <dt>Zjemnenie dynamiky</dt>
        <dd>
          Stíši hlasné pasáže, takže dialógy sú v pomere k výbuchom hlasnejšie; celok sa potom nastaví na cieľ. Pri
          zvuku 5.1 zdvihne aj stredový kanál s dialógmi, silné zjemnenie navyše stíši basový kanál LFE – dunenie,
          ktoré prechádza stenami. Mení charakter zvuku, preto je len na želanie.
        </dd>
        <dt>Každý diel zvlášť</dt>
        <dd>
          Každý súbor sa nastaví presne na cieľ – všetky diely seriálu sú rovnako hlasné, aj keď sú z rôznych zdrojov.
          Zladia sa aj jazykové stopy: prepnutie zo slovenčiny na originál nezmení hlasitosť.
        </dd>
        <dt>Celý výber spolu</dt>
        <dd>
          Zmerajú sa všetky vybrané súbory a všetky sa posunú o rovnakú hodnotu, ako album. Zámerné rozdiely ostanú
          (napríklad tichší záver) – hodí sa na koncert či film rozdelený na časti. Rozdiely medzi zdrojmi neodstráni.
        </dd>
        <dt>Obraz a zvuk</dt>
        <dd>
          Kvôli hlasitosti sa obraz nikdy neprekóduje, len skopíruje. Zvuk sa zakóduje znova – ak sa dá, rovnakým
          kodekom (AC-3 ostane AC-3, FLAC ostane FLAC). Stopa, ktorá už sedí, ostane úplne bez zmeny a hotový súbor sa
          ešte raz premeria.
        </dd>
      </dl>
    </details>
    <div class="pata">
      <p class="male tlmene">
        {#if vybrane.length}
          {pocet(vybrane.length, 'súbor', 'súbory', 'súborov')}{sObrazom
            ? ` – obraz sa prekóduje pri ${sObrazom}, ostatné sú rýchle`
            : ' – všetky rýchle, obraz sa len skopíruje'}.
          {#if cielLufs != null}
            Zvuk sa zmeria a upraví na {lufs(cielLufs)} LUFS{noc ? ' so zjemnením dynamiky' : ''}{seria === 'spolu' &&
            vybrane.length > 1
              ? ' – celý výber jedným posunom'
              : ''}.
          {/if}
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
  .subory > li.netreba,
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
    grid-template-columns: repeat(auto-fit, minmax(190px, 1fr));
    gap: var(--s2);
  }
  .profil {
    /* skrytý prepínač ostane v karte: bez toho by pretekal celé okno a pri kliknutí
       by prehliadač posunul celé okno mimo obrazovky (biela plocha) */
    position: relative;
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
  .profil:has(input:disabled) {
    opacity: 0.5;
    cursor: not-allowed;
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
  .ulohy > li {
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
  .uvod {
    max-width: 75ch;
  }
  .priecinok-konverzie {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2) var(--s3);
    padding: var(--s3) var(--s4);
    border-radius: var(--r-ctl);
    background: var(--sunken);
  }
  .priecinok-konverzie p {
    flex: 1;
    min-width: 240px;
    margin: 0;
  }
  .vysvetlenie dl {
    display: grid;
    grid-template-columns: minmax(140px, max-content) 1fr;
    gap: var(--s2) var(--s4);
    margin: var(--s3) 0 0;
    max-width: 90ch;
  }
  .vysvetlenie dt {
    font-weight: 600;
  }
  .vysvetlenie dd {
    margin: 0;
    color: var(--ink-2);
  }
  .hlasitost-stop {
    margin: 0;
    padding-left: var(--s5);
  }
  .ulohy > li.chyba .stav {
    color: var(--err);
  }
  .ulohy > li.hotovo .stav {
    color: var(--accent-ink);
  }
</style>
