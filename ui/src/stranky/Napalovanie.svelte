<script lang="ts">
  import { onMount, tick } from 'svelte'
  import { app, skus, toast } from '../lib/app.svelte'
  import { ChybaJadra, volaj } from '../lib/api'
  import { dlzka, lufs, pocet, velkost } from '../lib/format'
  import type { Napalovacka, PlanDisku, SuborZvuku, UlohaNapalovania } from '../lib/typy'
  import Ikona from '../components/Ikona.svelte'
  import Kometa from '../components/Kometa.svelte'
  import Segment from '../components/Segment.svelte'
  import { CIELE } from '../lib/zvuk'

  interface Info {
    system: 'windows' | 'macos' | 'linux'
    skusobne: boolean
    nastroj: string | null
    ffmpeg: boolean
    ffmpeg_doinstalovatelny: boolean
    priecinok: string
  }
  interface Skladba {
    id: number
    cesta: string
    nazov: string
    interpret: string
    album: string
    trvanie: number
  }
  type Cast = 'zvuk' | 'data' | 'obraz'

  /** sektorov za sekundu zvukového CD */
  const ZA_SEKUNDU = 75
  /** bežné CD-R (80 min), keď disk nie je vložený */
  const CD_80 = 360_000
  const DVD = 2_295_104

  // voľby si okno pamätá
  const ULOZENE = 'kometa-napalovanie'
  const predvolene = {
    cast: 'zvuk' as Cast,
    medzery: true,
    cdtext: true,
    ciel: '-14',
    rychlost: 'pomaly',
    overit: true,
    vysunut: true,
  }
  const zac = (() => {
    try {
      return { ...predvolene, ...JSON.parse(localStorage.getItem(ULOZENE) || '{}') }
    } catch {
      return predvolene
    }
  })()
  let cast = $state<Cast>(zac.cast)
  let medzery = $state<boolean>(zac.medzery)
  let cdtext = $state<boolean>(zac.cdtext)
  let ciel = $state<string>(CIELE.some((c) => c.id === zac.ciel) && zac.ciel !== 'vlastna' ? zac.ciel : '-14')
  let rychlost = $state<string>(zac.rychlost)
  let overit = $state<boolean>(zac.overit)
  let vysunut = $state<boolean>(zac.vysunut)
  $effect(() => {
    try {
      localStorage.setItem(ULOZENE, JSON.stringify({ cast, medzery, cdtext, ciel, rychlost, overit, vysunut }))
    } catch {
      /* bez pamäte */
    }
  })

  let info = $state<Info | null>(null)
  let mechaniky = $state<Napalovacka[]>([])
  let chybaMechanik = $state<string | null>(null)
  let vybrana = $state('')
  let hlada = $state(false)
  const mechanika = $derived(mechaniky.find((m) => m.cesta === vybrana) ?? null)
  const medium = $derived(mechanika?.medium ?? null)
  const uloha = $derived<UlohaNapalovania | null>(app.stav?.napalovanie?.uloha ?? null)
  const bezi = $derived(uloha?.stav === 'bezi')
  /** potvrdenie: „mazat“ (tlačidlo Vymazať disk), „napalit“ (disk s dátami sa pri napálení vymaže), „zrusit“ */
  let potvrdit = $state<'' | 'mazat' | 'napalit' | 'zrusit'>('')

  // ---- zvukové CD ----
  let skladby = $state<Skladba[]>([])
  let album = $state({ album: '', interpret: '' })
  let hlasitost = $state<'rovnako' | 'album' | 'bez'>('rovnako')
  let hlasitostRucne = $state(false)
  let nacitava = $state(false)
  let idSkladby = 0

  // ---- dátový disk a obraz ----
  let cesty = $state<string[]>([])
  let nazovDisku = $state('')
  let plan = $state<PlanDisku | null>(null)
  let planuje = $state(false)
  let obraz = $state<{ cesta: string; sektorov: number } | null>(null)

  // ---- mechaniky ----
  async function nacitatInfo() {
    info = (await skus<Info>('nap_info')) ?? info
  }
  async function obnovit(ticho = false) {
    if (hlada) return
    hlada = true
    const r = ticho
      ? await volaj<{ mechaniky: Napalovacka[]; chyba: string | null; bezi: boolean }>('nap_mechaniky').catch(() => null)
      : await skus<{ mechaniky: Napalovacka[]; chyba: string | null; bezi: boolean }>('nap_mechaniky')
    hlada = false
    if (!r) return
    mechaniky = r.mechaniky
    chybaMechanik = r.chyba
    if (!mechaniky.some((m) => m.cesta === vybrana)) vybrana = mechaniky[0]?.cesta ?? ''
  }
  onMount(() => {
    nacitatInfo()
    obnovit()
    const t = window.setInterval(() => {
      if (!bezi && !document.hidden) obnovit(true)
    }, 6000)
    return () => clearInterval(t)
  })
  async function vysunutDisk() {
    if (!vybrana) return
    await skus('nap_vysunut', vybrana)
    window.setTimeout(() => obnovit(true), 1500)
  }

  // ---- kapacita ----
  const kapacita = $derived.by(() => {
    if (!medium || !['prazdny', 'data'].includes(medium.stav)) return null
    const k = medium.stav === 'prazdny' ? Math.max(medium.volne, medium.kapacita) : medium.kapacita
    return k > 0 ? k : null
  })
  const sektorovZvuku = $derived(
    skladby.reduce((s, x, i) => s + Math.max(4 * ZA_SEKUNDU, Math.ceil(x.trvanie * ZA_SEKUNDU)) + (i && medzery ? 150 : 0), 0),
  )
  const miestoCd = $derived(medium?.cd && kapacita ? kapacita : CD_80)
  const miestoDat = $derived(kapacita ?? (plan && plan.sektorov > 358_400 ? DVD : CD_80))
  const ciselnyCiel = $derived(Number(ciel))

  // ---- skladby ----
  async function pridatSkladby(priecinok: boolean) {
    const vybrane = await skus<string[]>('nap_vybrat', priecinok ? 'zvuk_priecinok' : 'zvuk')
    if (!vybrane?.length) return
    nacitava = true
    const r = await skus<{ ffmpeg: boolean; subory: SuborZvuku[] }>('zvuk_nacitaj', vybrane)
    nacitava = false
    if (!r) return
    const chybne = r.subory.filter((s) => s.chyba)
    if (chybne.length) toast(`${pocet(chybne.length, 'súbor sa nedá', 'súbory sa nedajú', 'súborov sa nedá')} prečítať: ${chybne[0].nazov} – ${chybne[0].chyba}`, 'chyba')
    const nove = r.subory
      .filter((s) => !s.chyba)
      .map((s) => ({
        id: ++idSkladby,
        cesta: s.cesta,
        nazov: s.znacky?.nazov || s.nazov.replace(/\.[^.]+$/, ''),
        interpret: s.znacky?.interpret || '',
        album: s.znacky?.album || '',
        trvanie: s.trvanie ?? 0,
      }))
    skladby = [...skladby, ...nove]
    if (!album.album && !album.interpret) {
      const z = r.subory.find((s) => s.znacky?.album)?.znacky
      if (z) album = { album: z.album, interpret: z.interpret_albumu || z.interpret }
    }
  }
  // hlasitosť: skladby z jedného albumu zachovajú rozdiely, inak všetky rovnako hlasné
  $effect(() => {
    if (hlasitostRucne) return
    const albumy = new Set(skladby.map((s) => s.album.trim().toLowerCase()))
    hlasitost = skladby.length > 1 && albumy.size === 1 && !albumy.has('') ? 'album' : 'rovnako'
  })
  function posun(i: number, o: number) {
    const j = i + o
    if (j < 0 || j >= skladby.length) return
    const x = [...skladby]
    ;[x[i], x[j]] = [x[j], x[i]]
    skladby = x
  }

  // ---- dátový disk ----
  let planCasovac = 0
  async function naplanovat() {
    if (!cesty.length) {
      plan = null
      return
    }
    planuje = true
    plan = await skus<PlanDisku>('nap_data_plan', cesty, nazovDisku)
    planuje = false
  }
  $effect(() => {
    void cesty.length
    void nazovDisku
    clearTimeout(planCasovac)
    planCasovac = window.setTimeout(naplanovat, 300)
  })
  async function pridatNaDisk(priecinok: boolean) {
    const vybrane = await skus<string[]>('nap_vybrat', priecinok ? 'priecinok' : 'subory')
    if (!vybrane?.length) return
    cesty = [...cesty, ...vybrane.filter((c) => !cesty.includes(c))]
    if (!nazovDisku && priecinok) nazovDisku = vybrane[0].split(/[\\/]/).filter(Boolean).pop()?.slice(0, 16) ?? ''
  }
  async function vybratObraz() {
    const v = await skus<string[]>('nap_vybrat', 'obraz')
    if (!v?.length) return
    const r = await skus<{ sektorov: number; bajtov: number }>('nap_obraz_info', v[0])
    if (r) obraz = { cesta: v[0], sektorov: r.sektorov }
  }

  // ---- napálenie ----
  const potrebne = $derived(cast === 'zvuk' ? sektorovZvuku : cast === 'data' ? (plan?.sektorov ?? 0) : (obraz?.sektorov ?? 0))
  const miesto = $derived(cast === 'zvuk' ? miestoCd : miestoDat)
  const nezmesti = $derived(potrebne > 0 && kapacita != null && potrebne > miesto)
  const prekazka = $derived.by(() => {
    if (cast === 'zvuk' && !skladby.length) return 'Pridaj skladby.'
    if (cast === 'zvuk' && skladby.length > 99) return 'Na CD sa zmestí najviac 99 skladieb.'
    if (cast === 'zvuk' && info && !info.ffmpeg) return 'Na prípravu skladieb treba FFmpeg.'
    if (cast === 'data' && !cesty.length) return 'Pridaj súbory alebo priečinky.'
    if (cast === 'data' && plan?.chyby.length) return plan.chyby[0]
    if (cast === 'obraz' && !obraz) return 'Vyber obraz ISO.'
    if (!mechanika) return 'Pripoj napaľovačku.'
    if (!medium || ['ziadny', 'chyba', 'nepodporovany'].includes(medium.stav)) return medium?.text ?? 'Vlož disk.'
    if (cast === 'zvuk' && !medium.cd) return `Zvukové CD sa dá napáliť len na CD-R alebo CD-RW – v napaľovačke je ${medium.druh || 'iný disk'}.`
    if (medium.stav === 'data' && !medium.prepisovatelny) return medium.text
    if (nezmesti) return 'Nezmestí sa na disk.'
    return ''
  })
  function volby(vymazat: boolean) {
    return {
      rychlost,
      overit,
      vysunut,
      vymazat,
      medzery,
      cdtext: cdtext && info?.system === 'linux',
      hlasitost,
      ciel: ciselnyCiel,
    }
  }
  // priebeh je hore v karte – keď sa napaľovanie začne, ukáže sa, aj keď človek klikol dole
  let ukazatPriebeh = $state(false)
  $effect(() => {
    if (!ukazatPriebeh || !uloha) return
    ukazatPriebeh = false
    tick().then(() => document.getElementById('nap-priebeh')?.closest('section')?.scrollIntoView({ block: 'nearest' }))
  })
  async function spustit(druh: string, mech: string, data: unknown, v: ReturnType<typeof volby>) {
    try {
      await volaj('nap_spustit', druh, mech, data, v)
      ukazatPriebeh = true
    } catch (e) {
      toast(e instanceof ChybaJadra ? e.message : String(e), 'chyba')
    }
  }
  async function napalit(vymazat = false) {
    if (prekazka) return
    if (medium?.stav === 'data' && !vymazat) {
      potvrdit = 'napalit'
      return
    }
    potvrdit = ''
    let data: unknown
    if (cast === 'zvuk') {
      data = {
        skladby: skladby.map((s) => ({ cesta: s.cesta, nazov: s.nazov.trim(), interpret: s.interpret.trim() })),
        album,
      }
    } else if (cast === 'data') {
      data = { cesty, nazov: nazovDisku }
    } else {
      data = { cesta: obraz?.cesta }
    }
    await spustit(cast, vybrana, data, volby(vymazat))
  }
  async function ulozitObraz() {
    await spustit('iso', '', { cesty, nazov: nazovDisku }, volby(false))
  }
  async function vymazat(uplne: boolean) {
    potvrdit = ''
    await spustit('mazanie', vybrana, { uplne }, volby(true))
  }
  async function zrusit() {
    potvrdit = ''
    await skus('nap_zrusit')
  }

  // ---- texty ----
  const NADPISY: Record<UlohaNapalovania['druh'], string> = {
    zvuk: 'Napaľujem zvukové CD',
    data: 'Napaľujem dátový disk',
    obraz: 'Napaľujem obraz',
    iso: 'Ukladám obraz ISO',
    mazanie: 'Mažem disk',
  }
  const nadpis = $derived(
    !uloha
      ? ''
      : uloha.stav === 'bezi'
        ? NADPISY[uloha.druh]
        : uloha.stav === 'hotovo'
          ? 'Hotovo'
          : uloha.stav === 'zrusene'
            ? 'Zrušené'
            : 'Nepodarilo sa',
  )
  const nicivy = $derived(!!uloha && uloha.stav === 'bezi' && ['napaluje', 'uzatvara'].includes(uloha.faza))
  const kometaStav = $derived(
    uloha?.stav === 'hotovo' ? 'hotovo' : uloha?.stav === 'chyba' ? 'chyba' : uloha?.stav === 'zrusene' ? 'caka' : 'bezi',
  )
  const riadokPriebehu = $derived(
    uloha
      ? [
          `${Math.round(uloha.podiel * 100)} %`,
          uloha.rychlost ? `${uloha.rychlost.toLocaleString('sk-SK', { maximumFractionDigits: 1 })}×` : '',
          uloha.popis,
        ]
          .filter(Boolean)
          .join(' · ')
      : '',
  )
  /** Dĺžka CD v minútach („80:00“, nie „1:20:00“). */
  const casCd = (sektorov: number) => {
    const s = Math.round(sektorov / ZA_SEKUNDU)
    return `${Math.floor(s / 60)}:${String(s % 60).padStart(2, '0')}`
  }
  /** Veľkosť disku v desiatkových MB a GB – tak ju píšu výrobcovia diskov („700 MB“, „4,7 GB“). */
  const velkostDisku = (sektorov: number) => {
    const mb = (sektorov * 2048) / 1e6
    if (mb < 1) return velkost(sektorov * 2048)
    return mb < 1000
      ? `${Math.round(mb).toLocaleString('sk-SK')} MB`
      : `${(mb / 1000).toLocaleString('sk-SK', { maximumFractionDigits: 1 })} GB`
  }
  const percento = (a: number, b: number) => `${Math.min(100, (a / Math.max(1, b)) * 100).toFixed(1)}%`
  const CASTI = [
    { id: 'zvuk' as const, text: 'Zvukové CD', ikona: 'hudba' as const },
    { id: 'data' as const, text: 'Dátový disk', ikona: 'priecinok' as const },
    { id: 'obraz' as const, text: 'Obraz ISO', ikona: 'subor' as const },
  ]
  const systemText = $derived(info?.system === 'macos' ? 'v macOS' : 'v Linuxe')
</script>

<div class="stranka">
  <header>
    <h1>Napaľovanie</h1>
    <p class="tlmene">
      Napáľ zvukové CD do auta či starého prehrávača, dátové CD alebo DVD so súbormi, alebo hotový obraz ISO. Disk
      Kometa vždy uzavrie, aby ho prečítalo čo najviac zariadení.
    </p>
    {#if info?.skusobne}
      <div class="upozornenie" role="status">
        <Ikona meno="pozor" velkost={18} />
        <span class="male">
          Napaľovanie {systemText} je zatiaľ <strong>skúšobné</strong> – vyskúšané je vo Windows. Prvý raz radšej skús
          prepisovateľný disk (CD-RW).
        </span>
      </div>
    {/if}
    {#if info?.nastroj}
      <div class="upozornenie" role="status">
        <Ikona meno="pozor" velkost={18} />
        <span class="male vyber-text">{info.nastroj}</span>
      </div>
    {/if}
  </header>

  {#if uloha}
    <section class="plocha priebeh" aria-labelledby="nap-priebeh">
      <div class="zoznam-hlava">
        <h2 id="nap-priebeh">{nadpis}</h2>
        <span class="akcie">
          {#if bezi}
            {#if potvrdit === 'zrusit'}
              <span class="male upozornenie-text">Disk sa zrušením znehodnotí. Naozaj zrušiť?</span>
              <button class="tl" onclick={zrusit}>Áno, zrušiť</button>
              <button class="tl tiche" onclick={() => (potvrdit = '')}>Nie</button>
            {:else}
              <button class="tl" onclick={() => (nicivy ? (potvrdit = 'zrusit') : zrusit())}>
                <Ikona meno="zavriet" velkost={16} /> Zrušiť
              </button>
            {/if}
          {:else}
            {#if uloha.vysledok}
              <button class="tl tiche" onclick={() => skus('otvorit_subor', uloha?.vysledok)}>
                <Ikona meno="priecinok" velkost={16} /> Ukázať v priečinku
              </button>
            {/if}
            <button class="tl tiche" onclick={() => skus('nap_vycistit')}>
              <Ikona meno="vycistit" velkost={16} /> Vyčistiť
            </button>
          {/if}
        </span>
      </div>
      {#if bezi}
        <div class="riadok male">
          <strong>{uloha.text}</strong>
          <span class="nazov"></span>
          <span class="tlmene cisla">{riadokPriebehu}</span>
        </div>
      {/if}
      <div class="celkovo" class:zelene={uloha.stav === 'hotovo'}>
        <Kometa hodnota={uloha.podiel || null} stav={kometaStav} popis="Priebeh napaľovania" />
      </div>
      {#if !bezi}
        <p class="male stav-ulohy" class:chyba-text={uloha.stav === 'chyba'} role="status">{uloha.text}</p>
      {:else if uloha.druh !== 'iso'}
        <p class="male tlmene">Kým sa napaľuje, nevyberaj disk a nechaj Kometu zapnutú.</p>
      {/if}
    </section>
  {/if}

  <section class="plocha krok" aria-labelledby="nap-mechanika">
    <h2 id="nap-mechanika"><span class="cislo">1</span> Napaľovačka a disk</h2>
    <div class="mechanika">
      {#if mechaniky.length > 1}
        <label class="male">
          Napaľovačka
          <select class="vyber" bind:value={vybrana} disabled={bezi} aria-label="Napaľovačka">
            {#each mechaniky as m (m.cesta)}<option value={m.cesta}>{m.nazov}</option>{/each}
          </select>
        </label>
      {:else if mechanika}
        <strong>{mechanika.nazov}</strong>
      {/if}
      <span class="akcie">
        <button class="tl tiche" onclick={() => obnovit()} disabled={hlada || bezi}>
          <Ikona meno="znova" velkost={16} /> Obnoviť
        </button>
        {#if mechanika && medium?.prepisovatelny && medium.stav === 'data'}
          <button class="tl tiche" onclick={() => (potvrdit = 'mazat')} disabled={bezi}>Vymazať disk…</button>
        {/if}
        {#if mechanika}
          <button class="tl tiche" onclick={vysunutDisk} disabled={bezi}>Vysunúť</button>
        {/if}
      </span>
    </div>
    {#if hlada && !mechaniky.length}
      <p class="male tlmene" role="status">Hľadám napaľovačky…</p>
    {:else if chybaMechanik}
      <p class="male chyba-text" role="status">{chybaMechanik}</p>
    {:else if !mechaniky.length}
      <p class="male" role="status">Nenašiel som žiadnu napaľovačku CD/DVD. Pripoj ju a klikni na Obnoviť.</p>
    {:else if medium}
      <p class="male stav-disku" class:chyba-text={['chyba', 'nepodporovany'].includes(medium.stav)} role="status">
        <Ikona meno={medium.stav === 'prazdny' ? 'fajka' : 'cd'} velkost={16} />
        {medium.text}
      </p>
    {/if}
    {#if potvrdit === 'mazat'}
      <div class="potvrdenie" role="alertdialog" aria-label="Vymazať disk">
        <p class="male">Vymazať všetko na disku {medium?.druh}? Rýchle vymazanie trvá minútu–dve, úplné až pol hodiny.</p>
        <span class="akcie">
          <button class="tl hlavne" onclick={() => vymazat(false)}>Vymazať rýchlo</button>
          <button class="tl" onclick={() => vymazat(true)}>Vymazať úplne</button>
          <button class="tl tiche" onclick={() => (potvrdit = '')}>Nie</button>
        </span>
      </div>
    {/if}
  </section>

  <div class="casti">
    <Segment moznosti={CASTI} bind:hodnota={cast} popis="Čo napáliť" />
  </div>

  {#if cast === 'zvuk'}
    <section class="plocha krok" aria-labelledby="nap-skladby">
      <h2 id="nap-skladby"><span class="cislo">2</span> Skladby</h2>
      <p class="male tlmene">
        MP3, FLAC či iné skladby Kometa prevedie na zvuk CD a vyrovná ich hlasitosť. Také CD prehrá aj starý prehrávač
        a auto.
      </p>
      {#if info && !info.ffmpeg}
        <div class="upozornenie" role="status">
          <Ikona meno="pozor" velkost={18} />
          <span class="male">Na prípravu skladieb treba FFmpeg – doinštaluj ho v karte Konverzia zvuku.</span>
        </div>
      {/if}
      <div class="akcie">
        <button class="tl" onclick={() => pridatSkladby(false)} disabled={bezi || nacitava}>
          <Ikona meno="plus" velkost={16} /> Pridať skladby…
        </button>
        <button class="tl tiche" onclick={() => pridatSkladby(true)} disabled={bezi || nacitava}>
          <Ikona meno="priecinok" velkost={16} /> Pridať priečinok…
        </button>
        {#if skladby.length}
          <button class="tl tiche" onclick={() => (skladby = [])} disabled={bezi}>
            <Ikona meno="vycistit" velkost={16} /> Odstrániť všetky
          </button>
        {/if}
      </div>
      {#if nacitava}<p class="male tlmene" role="status">Načítavam skladby…</p>{/if}
      {#if skladby.length}
        <ul class="skladby" aria-label="Skladby na CD">
          {#each skladby as s, i (s.id)}
            <li>
              <span class="cisla male tlmene">{String(i + 1).padStart(2, '0')}</span>
              <input class="pole" bind:value={skladby[i].nazov} aria-label="Názov skladby {i + 1}" />
              <input class="pole" bind:value={skladby[i].interpret} placeholder={album.interpret || 'Interpret'}
                aria-label="Interpret skladby {i + 1}" />
              <span class="cisla male tlmene">{dlzka(s.trvanie)}</span>
              <span class="akcie">
                <button class="tl tiche ikona" onclick={() => posun(i, -1)} disabled={!i || bezi} aria-label="Skladba {i + 1} vyššie">
                  <Ikona meno="hore" velkost={16} />
                </button>
                <button class="tl tiche ikona" onclick={() => posun(i, 1)} disabled={i === skladby.length - 1 || bezi}
                  aria-label="Skladba {i + 1} nižšie">
                  <Ikona meno="dole" velkost={16} />
                </button>
                <button class="tl tiche ikona" onclick={() => (skladby = skladby.filter((x) => x.id !== s.id))} disabled={bezi}
                  aria-label="Odstrániť skladbu {i + 1}">
                  <Ikona meno="zavriet" velkost={16} />
                </button>
              </span>
            </li>
          {/each}
        </ul>
        <div class="miesto" class:plne={sektorovZvuku > miestoCd}>
          <div class="zoznam-hlava">
            <span class="male"><strong class="cisla">{casCd(sektorovZvuku)}</strong> z {casCd(miestoCd)}{medium?.cd && kapacita ? '' : ' (bežné CD-R)'}</span>
            <span class="male tlmene">{pocet(skladby.length, 'skladba', 'skladby', 'skladieb')}{medzery && skladby.length > 1 ? ' · s medzerami' : ''}</span>
          </div>
          <div class="stlpec" role="meter" aria-label="Zaplnenie CD" aria-valuemin="0" aria-valuemax={miestoCd} aria-valuenow={sektorovZvuku}>
            <span style:width={percento(sektorovZvuku, miestoCd)}></span>
          </div>
          {#if sektorovZvuku > miestoCd}
            <p class="male chyba-text">Skladby sa na CD nezmestia – odstráň niektoré (chýba {casCd(sektorovZvuku - miestoCd)}).</p>
          {/if}
        </div>
      {/if}
    </section>

    <section class="plocha krok" aria-labelledby="nap-zvuk">
      <h2 id="nap-zvuk"><span class="cislo">3</span> Zvuk a zápis</h2>
      <div class="volby">
        <label><span class="male">Hlasitosť</span>
          <select class="vyber" bind:value={hlasitost} onchange={() => (hlasitostRucne = true)}>
            <option value="rovnako">Všetky skladby rovnako hlasné</option>
            <option value="album">Ako album – zachovať rozdiely medzi skladbami</option>
            <option value="bez">Nemeniť</option>
          </select>
        </label>
        {#if hlasitost !== 'bez'}
          <label><span class="male">Cieľová hlasitosť</span>
            <select class="vyber" bind:value={ciel}>
              {#each CIELE.filter((c) => c.id !== 'vlastna') as c (c.id)}
                <option value={c.id}>{c.id === '-14' ? '−14 LUFS – blízko kúpeným CD (odporúčané)' : c.text.replace(' (odporúčané)', '')}</option>
              {/each}
            </select>
          </label>
        {/if}
        <label><span class="male">Rýchlosť zápisu</span>
          <select class="vyber" bind:value={rychlost}>
            <option value="pomaly">Pomalšia – istejšie pre staré prehrávače a auto (odporúčané)</option>
            <option value="najvyssia">Najvyššia</option>
          </select>
        </label>
      </div>
      <div class="profily dve" role="radiogroup" aria-label="Medzery medzi skladbami">
        <label class="profil" class:aktivny={medzery}>
          <input type="radio" name="medzery" value={true} bind:group={medzery} />
          <strong>2 sekundy ticha</strong>
          <span class="male format">bežné CD</span>
          <span class="male tlmene">Medzi skladbami je krátka pauza – ako na väčšine kúpených CD.</span>
        </label>
        <label class="profil" class:aktivny={!medzery}>
          <input type="radio" name="medzery" value={false} bind:group={medzery} />
          <strong>Bez medzier</strong>
          <span class="male format">koncert, mix</span>
          <span class="male tlmene">Skladby idú plynulo za sebou – pre živé nahrávky a mixy bez prestávok.</span>
        </label>
      </div>
      {#if info?.system === 'linux'}
        <label class="volba">
          <input type="checkbox" bind:checked={cdtext} /> Zapísať názvy skladieb (CD-Text) – ukážu sa na displeji prehrávačov,
          ktoré to vedia
        </label>
        {#if cdtext}
          <div class="editor" role="group" aria-label="Album na CD">
            <label><span class="male">Album</span><input class="pole" bind:value={album.album} /></label>
            <label><span class="male">Interpret albumu</span><input class="pole" bind:value={album.interpret} /></label>
          </div>
          <p class="male tlmene">CD-Text nepozná slovenské písmená – názvy sa zapíšu bez diakritiky.</p>
        {/if}
      {:else}
        <p class="male tlmene">Názvy skladieb na displej prehrávača (CD-Text) Kometa zapíše v ďalšej verzii.</p>
      {/if}
      <label class="volba"><input type="checkbox" bind:checked={overit} /> Po napálení overiť CD</label>
      <label class="volba"><input type="checkbox" bind:checked={vysunut} /> Po dokončení vysunúť disk</label>
      {@render pata('Napáliť CD')}
    </section>
  {:else if cast === 'data'}
    <section class="plocha krok" aria-labelledby="nap-subory">
      <h2 id="nap-subory"><span class="cislo">2</span> Súbory a priečinky</h2>
      <p class="male tlmene">
        Na disk pôjdu súbory aj celé priečinky s pôvodnými menami. Tip: MP3 CD prehrá väčšina áut – na jedno CD sa zmestí
        asi 10 hodín hudby.
      </p>
      <div class="akcie">
        <button class="tl" onclick={() => pridatNaDisk(false)} disabled={bezi}>
          <Ikona meno="plus" velkost={16} /> Pridať súbory…
        </button>
        <button class="tl tiche" onclick={() => pridatNaDisk(true)} disabled={bezi}>
          <Ikona meno="priecinok" velkost={16} /> Pridať priečinok…
        </button>
        {#if cesty.length}
          <button class="tl tiche" onclick={() => (cesty = [])} disabled={bezi}>
            <Ikona meno="vycistit" velkost={16} /> Odstrániť všetko
          </button>
        {/if}
      </div>
      {#if cesty.length}
        <ul class="cesty" aria-label="Na disk">
          {#each cesty as c (c)}
            <li>
              <Ikona meno="subor" velkost={16} />
              <span class="male vyber-text" title={c}>{c}</span>
              <button class="tl tiche ikona" onclick={() => (cesty = cesty.filter((x) => x !== c))} disabled={bezi} aria-label="Odstrániť {c}">
                <Ikona meno="zavriet" velkost={16} />
              </button>
            </li>
          {/each}
        </ul>
        <label class="sirka"><span class="male">Názov disku</span>
          <input class="pole" bind:value={nazovDisku} maxlength="32" placeholder="Kometa" />
        </label>
        {#if plan}
          <div class="miesto" class:plne={plan.sektorov > miestoDat}>
            <div class="zoznam-hlava">
              <span class="male"><strong class="cisla">{velkostDisku(plan.sektorov)}</strong> z {velkostDisku(miestoDat)}{kapacita ? '' : plan.sektorov > 358_400 ? ' (bežné DVD)' : ' (bežné CD-R)'}</span>
              <span class="male tlmene">{pocet(plan.suborov, 'súbor', 'súbory', 'súborov')} · {pocet(plan.priecinkov, 'priečinok', 'priečinky', 'priečinkov')}{planuje ? ' · počítam…' : ''}</span>
            </div>
            <div class="stlpec" role="meter" aria-label="Zaplnenie disku" aria-valuemin="0" aria-valuemax={miestoDat} aria-valuenow={plan.sektorov}>
              <span style:width={percento(plan.sektorov, miestoDat)}></span>
            </div>
          </div>
          {#each plan.chyby as ch (ch)}<p class="male chyba-text">{ch}</p>{/each}
          {#if plan.upozornenia.length}
            <details class="male">
              <summary>{pocet(plan.upozornenia.length, 'meno sa zmení', 'mená sa zmenia', 'mien sa zmení')} alebo vynechá</summary>
              <ul class="upozornenia">{#each plan.upozornenia as u (u)}<li>{u}</li>{/each}</ul>
            </details>
          {/if}
        {/if}
      {/if}
    </section>
    <section class="plocha krok" aria-labelledby="nap-zapis">
      <h2 id="nap-zapis"><span class="cislo">3</span> Zápis</h2>
      {@render volbyZapisu()}
      {@render pata('Napáliť disk', true)}
    </section>
  {:else}
    <section class="plocha krok" aria-labelledby="nap-obraz">
      <h2 id="nap-obraz"><span class="cislo">2</span> Obraz ISO</h2>
      <div class="akcie">
        <button class="tl" onclick={vybratObraz} disabled={bezi}><Ikona meno="subor" velkost={16} /> Vybrať obraz…</button>
      </div>
      {#if obraz}
        <p class="male"><strong class="vyber-text" title={obraz.cesta}>{obraz.cesta.split(/[\\/]/).pop()}</strong> · {velkostDisku(obraz.sektorov)}</p>
        {#if nezmesti}<p class="male chyba-text">Obraz sa na tento disk nezmestí ({velkostDisku(miesto)}).</p>{/if}
      {/if}
      {@render volbyZapisu()}
      {@render pata('Napáliť obraz')}
    </section>
  {/if}
</div>

{#snippet volbyZapisu()}
  <div class="volby">
    <label><span class="male">Rýchlosť zápisu</span>
      <select class="vyber" bind:value={rychlost}>
        <option value="pomaly">Pomalšia – istejšia (odporúčané)</option>
        <option value="najvyssia">Najvyššia</option>
      </select>
    </label>
  </div>
  <label class="volba"><input type="checkbox" bind:checked={overit} /> Po napálení overiť disk (porovná ho s obrazom)</label>
  <label class="volba"><input type="checkbox" bind:checked={vysunut} /> Po dokončení vysunúť disk</label>
{/snippet}

{#snippet pata(text: string, obrazTiez = false)}
  {#if potvrdit === 'napalit'}
    <div class="potvrdenie" role="alertdialog" aria-label="Disk nie je prázdny">
      <p class="male">
        Na disku {medium?.druh} sú dáta – {medium?.bez_mazania ? 'pri napálení sa prepíšu' : 'pred napálením sa vymažú'}.
        Pokračovať?
      </p>
      <span class="akcie">
        <button class="tl hlavne" onclick={() => napalit(true)}>{medium?.bez_mazania ? 'Prepísať a napáliť' : 'Vymazať a napáliť'}</button>
        <button class="tl tiche" onclick={() => (potvrdit = '')}>Nie</button>
      </span>
    </div>
  {/if}
  <div class="pata">
    <p class="male" class:tlmene={!prekazka || prekazka === 'Pridaj skladby.'} class:chyba-text={!!prekazka && !['Pridaj skladby.', 'Pridaj súbory alebo priečinky.', 'Vyber obraz ISO.'].includes(prekazka)}>
      {#if prekazka}
        {prekazka}
      {:else if cast === 'zvuk'}
        {pocet(skladby.length, 'skladba', 'skladby', 'skladieb')} · {casCd(sektorovZvuku)}{hlasitost === 'bez' ? '' : ` · hlasitosť na ${lufs(ciselnyCiel)} LUFS`} → {medium?.druh}
      {:else}
        {velkostDisku(potrebne)} → {medium?.druh}
      {/if}
    </p>
    <span class="akcie">
      {#if obrazTiez}
        <button class="tl tiche" onclick={ulozitObraz} disabled={bezi || !cesty.length || !!plan?.chyby.length}
          title="Uloží obraz ISO do priečinka konverzií – napáliť ho môžeš neskôr">Len uložiť obraz ISO</button>
      {/if}
      <button class="tl hlavne" onclick={() => napalit()} disabled={bezi || !!prekazka}>
        <Ikona meno="napalit" velkost={18} /> {text}
      </button>
    </span>
  </div>
{/snippet}

<style>
  .stranka {
    max-width: 1000px;
    padding: var(--s8) var(--s8) var(--s10);
  }
  header p {
    margin-top: var(--s1);
    max-width: 75ch;
  }
  .upozornenie {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2) var(--s3);
    margin-top: var(--s2);
    padding: var(--s3) var(--s4);
    border-radius: var(--r-ctl);
    background: var(--warn-soft);
  }
  .upozornenie-text {
    color: var(--warn, var(--ink-2));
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
  .krok > p {
    margin: 0;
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
  .casti {
    margin-top: var(--s5);
  }
  .mechanika {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s2) var(--s3);
  }
  .mechanika label {
    display: inline-flex;
    align-items: center;
    gap: var(--s2);
  }
  .stav-disku {
    display: flex;
    align-items: center;
    gap: var(--s2);
    margin: 0;
  }
  .potvrdenie {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s2) var(--s3);
    padding: var(--s3) var(--s4);
    border-radius: var(--r-ctl);
    background: var(--warn-soft);
  }
  .potvrdenie p {
    margin: 0;
    flex: 1;
    min-width: 220px;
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
    align-items: center;
    gap: var(--s1);
  }
  .tl.ikona {
    padding: 4px;
  }
  .skladby,
  .cesty {
    display: grid;
    gap: 2px;
    max-height: 520px;
    overflow: auto;
    list-style: none;
    padding: 0;
    margin: 0;
  }
  .skladby > li {
    display: grid;
    grid-template-columns: 2.2em 2fr 1fr auto auto;
    gap: var(--s2);
    align-items: center;
    padding: var(--s1) var(--s2);
    border-radius: var(--r-ctl);
  }
  .cesty > li {
    display: grid;
    grid-template-columns: auto 1fr auto;
    gap: var(--s2);
    align-items: center;
    padding: 2px var(--s2);
    border-radius: var(--r-ctl);
  }
  .skladby > li:hover,
  .cesty > li:hover {
    background: var(--sunken);
  }
  .miesto {
    display: grid;
    gap: var(--s1);
  }
  .stlpec {
    height: 8px;
    border-radius: 999px;
    background: var(--sunken);
    overflow: hidden;
  }
  .stlpec span {
    display: block;
    height: 100%;
    border-radius: 999px;
    background: var(--accent);
  }
  .miesto.plne .stlpec span {
    background: var(--err);
  }
  .upozornenia {
    max-height: 160px;
    overflow: auto;
    margin: var(--s1) 0 0;
    padding-left: var(--s4);
  }
  .chyba-text {
    color: var(--err);
  }
  .editor {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(200px, 1fr));
    gap: var(--s2) var(--s3);
  }
  .editor label,
  .volby label,
  label.sirka {
    display: grid;
    gap: var(--s1);
  }
  .volby {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
    gap: var(--s3);
  }
  .profily {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
    gap: var(--s2);
  }
  .profil {
    /* skrytý prepínač ostane v karte (inak by pri kliknutí posunul celé okno) */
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
  .pata {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s3);
  }
  .pata p {
    flex: 1;
    min-width: 200px;
    margin: 0;
  }
  .priebeh {
    display: grid;
    gap: var(--s2);
    margin-top: var(--s5);
    padding: var(--s4) var(--s5);
  }
  .priebeh h2 {
    font-size: var(--t-m, 1rem);
  }
  .riadok {
    display: flex;
    align-items: baseline;
    gap: var(--s2);
    min-width: 0;
  }
  .riadok .nazov {
    flex: 1;
  }
  .celkovo.zelene {
    --accent: var(--ok);
  }
  .stav-ulohy,
  .priebeh > p.tlmene {
    margin: 0;
  }
  @media (max-width: 640px) {
    .skladby > li {
      grid-template-columns: 2.2em 1fr auto;
    }
  }
</style>
