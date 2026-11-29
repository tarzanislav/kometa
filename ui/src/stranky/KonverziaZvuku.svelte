<script lang="ts">
  import { onMount, untrack } from 'svelte'
  import { app, skus, toast } from '../lib/app.svelte'
  import { dlzka, lufs, pocet, velkost, zostava } from '../lib/format'
  import type { PlanZvuku, PrehladHlasitosti, SuborZvuku, UlohaZvuku, Znacky } from '../lib/typy'
  import Ikona from '../components/Ikona.svelte'
  import Kometa from '../components/Kometa.svelte'

  interface Info {
    ffmpeg: boolean
    priecinok: string
    ffmpeg_doinstalovatelny: boolean
    kodery: { mp3: boolean; opus: boolean; vorbis: boolean } | null
    jadra: number
    vzor: string
  }
  type IdFormatu = 'mp3' | 'aac' | 'opus' | 'vorbis' | 'wma' | 'flac' | 'alac' | 'wav'
  type VolbaObalu = 'zachovat' | 'odstranit' | { subor: string }

  const FORMATY: { id: IdFormatu; nazov: string; format: string; popis: string; koder?: 'mp3' | 'opus' | 'vorbis' }[] = [
    { id: 'mp3', nazov: 'MP3', format: 'prehrá všetko', popis: 'Autorádio, starý prehrávač, telefón – MP3 prehrá každé zariadenie.', koder: 'mp3' },
    { id: 'aac', nazov: 'AAC', format: 'M4A', popis: 'Lepší zvuk ako MP3 pri rovnakej veľkosti. iPhone, Android, väčšina áut.' },
    { id: 'opus', nazov: 'Opus', format: 'najúspornejší', popis: 'Najlepší zvuk v malom súbore. Telefóny, VLC, foobar2000 – staré prehrávače nie.', koder: 'opus' },
    { id: 'vorbis', nazov: 'Ogg Vorbis', format: 'OGG', popis: 'Voľný formát s dobrým zvukom – Android, hry, VLC.', koder: 'vorbis' },
    { id: 'wma', nazov: 'WMA', format: 'Windows Media', popis: 'Pre staršie zariadenia, ktoré chcú WMA. Inak radšej MP3 alebo AAC.' },
    { id: 'flac', nazov: 'FLAC', format: 'bezstratovo', popis: 'Presná kópia zvuku asi v polovičnej veľkosti oproti WAV – na archív a dobré prehrávače.' },
    { id: 'alac', nazov: 'ALAC', format: 'bezstratovo · M4A', popis: 'Bezstratový formát Apple – iPhone, iTunes a Hudba v Macu.' },
    { id: 'wav', nazov: 'WAV', format: 'nekomprimovaný', popis: 'Surový zvuk pre strihové programy a napaľovanie CD. Veľký súbor.' },
  ]
  const MP3_KVALITY = [
    { id: 'v0', text: 'VBR V0 – ≈ 245 kb/s, najvyššia' },
    { id: 'v1', text: 'VBR V1 – ≈ 225 kb/s' },
    { id: 'v2', text: 'VBR V2 – ≈ 190 kb/s (odporúčané)' },
    { id: 'v3', text: 'VBR V3 – ≈ 175 kb/s' },
    { id: 'v4', text: 'VBR V4 – ≈ 165 kb/s' },
    { id: 'v5', text: 'VBR V5 – ≈ 130 kb/s' },
    { id: 'v6', text: 'VBR V6 – ≈ 115 kb/s' },
    { id: 'v7', text: 'VBR V7 – ≈ 100 kb/s' },
    { id: 'v8', text: 'VBR V8 – ≈ 85 kb/s' },
    { id: 'v9', text: 'VBR V9 – ≈ 65 kb/s, najmenší súbor' },
    { id: 'c320', text: 'CBR 320 kb/s – stála rýchlosť' },
    { id: 'c256', text: 'CBR 256 kb/s' },
    { id: 'c192', text: 'CBR 192 kb/s' },
    { id: 'c160', text: 'CBR 160 kb/s' },
    { id: 'c128', text: 'CBR 128 kb/s' },
  ]
  const VYSVETLENIE: Record<IdFormatu, string> = {
    mp3: 'VBR mení rýchlosť podľa hudby – zložitá pasáž dostane viac, tichá menej, takže pri rovnakej veľkosti znie lepšie. V2 je pre väčšinu ľudí na nerozoznanie od CD, V0 je istota pre náročných. Stálu rýchlosť (CBR) zvoľ len pre zariadenie, ktoré VBR nezvládne.',
    aac: 'Kodér AAC z FFmpeg so stálou rýchlosťou. 256 kb/s je na nerozoznanie od originálu, 192 kb/s stačí na bežné počúvanie.',
    opus: 'Opus pri 128 kb/s znie ako originál, 96 kb/s stačí do slúchadiel a 64 kb/s na hovorené slovo. Zvuk sa vždy prevzorkuje na 48 kHz – tak Opus pracuje.',
    vorbis: 'Kvalita q6 (≈ 192 kb/s) je na nerozoznanie od originálu, q4 (≈ 128 kb/s) stačí na bežné počúvanie.',
    wma: 'WMA so stálou rýchlosťou; 192 kb/s je dobrá kvalita. Najviac dva kanály – priestorový zvuk sa zmieša do sterea.',
    flac: 'Úroveň mení len veľkosť súboru a rýchlosť kódovania – zvuk je vždy bitovo rovnaký ako originál. 8 dá najmenší súbor, 0 je najrýchlejšia.',
    alac: 'Bezstratovo – zvuk je bitovo rovnaký ako originál. Bitová hĺbka je v rozšírených voľbách.',
    wav: '16 bitov je kvalita CD, 24 bitov sa hodí na strih a ďalšie úpravy. Pri znížení z 24 na 16 bitov sa pridá jemný šum (dithering), aby sa nestratili najtichšie detaily.',
  }
  const CIELE = [
    { id: '-14', text: '−14 LUFS – ako Spotify a YouTube' },
    { id: '-16', text: '−16 LUFS – mobil, auto, Apple Music (odporúčané)' },
    { id: '-18', text: '−18 LUFS – ako ReplayGain' },
    { id: '-23', text: '−23 LUFS – vysielanie EBU R128, veľká dynamika' },
    { id: 'vlastna', text: 'Vlastná' },
  ]
  const ZASTUPNE = ['interpret', 'interpret_albumu', 'album', 'rok', 'zaner', 'cislo', 'disk', 'nazov', 'subor']

  // voľby si okno pamätá
  const ULOZENE = 'kometa-konverzia-zvuku'
  const predvolene = {
    format: 'mp3' as IdFormatu,
    mp3: 'v2',
    aac: 256,
    opus: 128,
    vorbis: 6,
    wma: 192,
    flac: 5,
    hlbka: 0,
    frekvencia: 0,
    kanaly: 0,
    pomenovanie: 'struktura',
    vzor: '{interpret_albumu}/{album} ({rok})/{cislo} - {nazov}',
    bez_diakritiky: false,
    kam: 'priecinok',
    do_kosa: false,
    obal_k_vysledku: false,
    hlasitost: 'bez',
    ciel: '-16',
    vlastna: -16,
    album: false,
    naraz: 0,
    podpriecinky: true,
  }
  const zac = (() => {
    try {
      return { ...predvolene, ...JSON.parse(localStorage.getItem(ULOZENE) || '{}') }
    } catch {
      return predvolene
    }
  })()
  let format = $state<IdFormatu>(zac.format)
  let mp3 = $state<string>(zac.mp3)
  let aac = $state<number>(zac.aac)
  let opus = $state<number>(zac.opus)
  let vorbis = $state<number>(zac.vorbis)
  let wma = $state<number>(zac.wma)
  let flac = $state<number>(zac.flac)
  let hlbka = $state<number>(zac.hlbka)
  let frekvencia = $state<number>(zac.frekvencia)
  let kanaly = $state<number>(zac.kanaly)
  let pomenovanie = $state<string>(zac.pomenovanie)
  let vzor = $state<string>(zac.vzor)
  let bezDiakritiky = $state<boolean>(zac.bez_diakritiky)
  let kam = $state<string>(zac.kam)
  let doKosa = $state<boolean>(zac.do_kosa)
  let obalKVysledku = $state<boolean>(zac.obal_k_vysledku)
  let hlasitost = $state<string>(zac.hlasitost)
  let ciel = $state<string>(zac.ciel)
  let vlastna = $state<number>(zac.vlastna)
  let album = $state<boolean>(zac.album)
  let naraz = $state<number>(zac.naraz)
  let podpriecinky = $state<boolean>(zac.podpriecinky)

  const cielLufs = $derived(
    ciel === 'vlastna' ? Math.min(-9, Math.max(-31, Number.isFinite(vlastna) ? vlastna : -16)) : Number(ciel),
  )
  const volby = $derived({
    format,
    mp3,
    aac,
    opus,
    vorbis,
    wma,
    flac,
    hlbka,
    frekvencia,
    kanaly,
    pomenovanie,
    vzor,
    bez_diakritiky: bezDiakritiky,
    kam,
    do_kosa: doKosa,
    obal_k_vysledku: obalKVysledku,
    hlasitost,
    ciel: cielLufs,
    album,
    naraz,
  })
  $effect(() => {
    try {
      localStorage.setItem(ULOZENE, JSON.stringify({ ...volby, ciel, vlastna, podpriecinky }))
    } catch {
      /* bez pamäte */
    }
  })

  let info = $state<Info | null>(null)
  let subory = $state<SuborZvuku[]>([])
  let oznacene = $state<Set<string>>(new Set())
  /** upravené značky (cesta → značky) */
  let upravene = $state<Record<string, Znacky>>({})
  let obaly = $state<Record<string, VolbaObalu>>({})
  /** náhľady obalov: cesta súboru alebo obrázka → adresa data: */
  let nahlady = $state<Record<string, string | null>>({})
  let plan = $state<Record<string, PlanZvuku>>({})
  let chybaVzoru = $state<string | null>(null)
  let nacitava = $state(false)
  let cesta = $state('')
  let otvoreny = $state<string | null>(null)
  let potvrdit = $state(false)
  let vzorNazvu = $state('{cislo} - {nazov}')
  let hromadne = $state<Partial<Record<keyof Znacky, string>>>({})

  const ulohy = $derived<UlohaZvuku[]>(app.stav?.zvuk?.ulohy ?? [])
  const platne = $derived(subory.filter((s) => !s.chyba))
  const vybrane = $derived(platne.filter((s) => oznacene.has(s.cesta) && !plan[s.cesta]?.chyba))
  const oznaceneSubory = $derived(platne.filter((s) => oznacene.has(s.cesta)))
  const bezi = $derived(ulohy.some((u) => u.stav === 'caka' || u.stav === 'bezi'))
  const skoncene = $derived(ulohy.filter((u) => !['caka', 'bezi'].includes(u.stav)).length)
  const formatInfo = $derived(FORMATY.find((f) => f.id === format)!)
  const bezstratovy = $derived(['flac', 'alac', 'wav'].includes(format))

  function chybaKodera(f: (typeof FORMATY)[number]): boolean {
    return !!(f.koder && info?.kodery && !info.kodery[f.koder])
  }

  const znackySuboru = (s: SuborZvuku): Znacky => upravene[s.cesta] ?? s.znacky ?? prazdne()
  function prazdne(): Znacky {
    return { interpret: '', interpret_albumu: '', album: '', rok: '', zaner: '', cislo: null, skladieb: null, disk: null, diskov: null, nazov: '' }
  }

  async function nacitatInfo() {
    info = (await skus<Info>('zvuk_info')) ?? info
  }
  onMount(() => {
    nacitatInfo()
    const t = window.setInterval(() => {
      if (!info?.ffmpeg) nacitatInfo()
    }, 3000)
    return () => clearInterval(t)
  })

  // ---- súbory ----
  async function nacitat(cesty: string[]) {
    if (!cesty.length) return
    nacitava = true
    const r = await skus<{ ffmpeg: boolean; subory: SuborZvuku[] }>('zvuk_nacitaj', cesty, podpriecinky)
    nacitava = false
    if (!r) return
    if (!r.ffmpeg) {
      toast('Na konverziu treba FFmpeg – doinštaluj ho tlačidlom hore.', 'chyba')
      return
    }
    if (!r.subory.length) {
      toast('Nenašiel som žiadny zvukový súbor.', 'info')
      return
    }
    const mapa = new Map(subory.map((s) => [s.cesta, s]))
    const ozn = new Set(oznacene)
    for (const s of r.subory) {
      if (!mapa.has(s.cesta) && !s.chyba) ozn.add(s.cesta)
      mapa.set(s.cesta, s)
    }
    subory = [...mapa.values()]
    oznacene = ozn
  }

  async function vybrat(priecinky: boolean) {
    const r = await skus<string[]>('zvuk_vybrat', priecinky)
    if (r?.length) await nacitat(r)
  }

  async function nacitatCestu(e: SubmitEvent) {
    e.preventDefault()
    const c = cesta.trim()
    if (!c) return
    await nacitat([c])
    cesta = ''
  }

  function prepni(c: string) {
    const s = new Set(oznacene)
    if (s.has(c)) s.delete(c)
    else s.add(c)
    oznacene = s
  }

  function vycistitZoznam() {
    subory = []
    oznacene = new Set()
    upravene = {}
    obaly = {}
    plan = {}
    otvoreny = null
  }

  // ---- náhľady obalov (len pre súbory, ktoré vidno) ----
  const vRade: string[] = []
  let nacitavaNahlady = 0
  function dalsiNahlad() {
    while (nacitavaNahlady < 4 && vRade.length) {
      const c = vRade.shift()!
      nacitavaNahlady++
      skus<{ nahlad: string | null }>('zvuk_obal', c).then((r) => {
        nahlady = { ...nahlady, [c]: r?.nahlad ?? null }
        nacitavaNahlady--
        dalsiNahlad()
      })
    }
  }
  function nahladObalu(uzol: HTMLElement, c: string) {
    const o = new IntersectionObserver((z) => {
      if (z.some((x) => x.isIntersecting)) {
        o.disconnect()
        if (!(c in nahlady) && !vRade.includes(c)) {
          vRade.push(c)
          dalsiNahlad()
        }
      }
    })
    o.observe(uzol)
    return { destroy: () => o.disconnect() }
  }
  function obrazokSuboru(s: SuborZvuku): string | null | undefined {
    const o = obaly[s.cesta]
    if (o === 'odstranit') return null
    if (o && typeof o === 'object') return nahlady[o.subor]
    return s.obal ? nahlady[s.cesta] : null
  }

  // ---- plán (kam pôjde každý súbor) ----
  let poradiePlanu = 0
  let casovacPlanu = 0
  function preplanuj() {
    clearTimeout(casovacPlanu)
    casovacPlanu = window.setTimeout(() => {
      const zoznam = platne.map((s) => ({ cesta: s.cesta, koren: s.koren, znacky: znackySuboru(s) }))
      if (!zoznam.length) {
        plan = {}
        return
      }
      const poradie = ++poradiePlanu
      skus<{ subory: PlanZvuku[]; chyba_vzoru: string | null }>('zvuk_plan', zoznam, volby).then((r) => {
        // neskorá odpoveď na staršie voľby sa zahodí
        if (!r?.subory || poradie !== poradiePlanu) return
        plan = Object.fromEntries(r.subory.map((p) => [p.cesta, p]))
        chybaVzoru = r.chyba_vzoru
      })
    }, 200)
  }
  $effect(() => {
    // plán závisí od súborov, značiek a volieb
    void [platne, upravene, volby]
    untrack(preplanuj)
  })

  // ---- značky ----
  function upravZnacky(s: SuborZvuku, zmena: Partial<Znacky>) {
    upravene = { ...upravene, [s.cesta]: { ...znackySuboru(s), ...zmena } }
  }
  function textZnacky(s: SuborZvuku, k: keyof Znacky, e: Event) {
    const x = (e.currentTarget as HTMLInputElement).value
    const cislo = ['cislo', 'skladieb', 'disk', 'diskov'].includes(k)
    upravZnacky(s, { [k]: cislo ? (x.trim() && Number(x) > 0 ? Math.round(Number(x)) : null) : x })
  }
  const POLIA_HROMADNE: { k: keyof Znacky; text: string }[] = [
    { k: 'interpret', text: 'Interpret' },
    { k: 'interpret_albumu', text: 'Interpret albumu' },
    { k: 'album', text: 'Album' },
    { k: 'rok', text: 'Rok' },
    { k: 'zaner', text: 'Žáner' },
    { k: 'disk', text: 'Disk' },
  ]
  /** Spoločná hodnota značky vo výbere, alebo null, keď sa líši. */
  function spolocna(k: keyof Znacky): string | null {
    const hodnoty = new Set(oznaceneSubory.map((s) => String(znackySuboru(s)[k] ?? '')))
    return hodnoty.size === 1 ? [...hodnoty][0] : null
  }
  function pouzitHromadne() {
    const zmeny = Object.entries(hromadne).filter(([, x]) => x !== undefined) as [keyof Znacky, string][]
    if (!zmeny.length || !oznaceneSubory.length) return
    const nove = { ...upravene }
    for (const s of oznaceneSubory) {
      const z = { ...znackySuboru(s) } as Record<string, unknown>
      for (const [k, x] of zmeny) {
        z[k] = k === 'disk' ? (x.trim() && Number(x) > 0 ? Math.round(Number(x)) : null) : x.trim()
      }
      nove[s.cesta] = z as unknown as Znacky
    }
    upravene = nove
    hromadne = {}
    toast(`Značky upravené: ${pocet(oznaceneSubory.length, 'súbor', 'súbory', 'súborov')}.`, 'ok')
  }
  function ocislovat() {
    const nove = { ...upravene }
    const n = oznaceneSubory.length
    oznaceneSubory.forEach((s, i) => {
      nove[s.cesta] = { ...znackySuboru(s), cislo: i + 1, skladieb: n }
    })
    upravene = nove
    toast(`Očíslované 1 – ${n} podľa poradia v zozname.`, 'ok')
  }
  async function zNazvu() {
    if (!oznaceneSubory.length) return
    const r = await skus<(Partial<Znacky> | null)[]>('zvuk_znacky_z_nazvu', oznaceneSubory.map((s) => s.cesta), vzorNazvu)
    if (!r) return
    const mena = ZASTUPNE.filter((m) => vzorNazvu.includes(`{${m}}`) && m !== 'subor') as (keyof Znacky)[]
    const nove = { ...upravene }
    let n = 0
    oznaceneSubory.forEach((s, i) => {
      const z = r[i]
      if (!z) return
      n++
      const vysledok = { ...znackySuboru(s) } as Record<string, unknown>
      for (const m of mena) vysledok[m] = z[m] ?? (['cislo', 'disk'].includes(m) ? null : '')
      nove[s.cesta] = vysledok as unknown as Znacky
    })
    upravene = nove
    toast(
      n ? `Značky z názvu: ${n} z ${oznaceneSubory.length}.` : 'Názvy súborov nezodpovedajú vzoru.',
      n ? 'ok' : 'info',
    )
  }
  async function obalZoSuboru() {
    const r = await skus<{ cesta: string; nahlad: string | null } | null>('zvuk_obal_vybrat')
    if (!r) return
    nahlady = { ...nahlady, [r.cesta]: r.nahlad }
    const nove = { ...obaly }
    for (const s of oznaceneSubory) nove[s.cesta] = { subor: r.cesta }
    obaly = nove
  }
  function nastavObal(o: VolbaObalu) {
    const nove = { ...obaly }
    for (const s of oznaceneSubory) nove[s.cesta] = o
    obaly = nove
  }
  const obalPreJadro = (o: VolbaObalu | undefined) => (o === undefined ? 'zachovat' : o)

  async function ulozitDoOriginalov() {
    const zoznam = oznaceneSubory.map((s) => ({ cesta: s.cesta, znacky: znackySuboru(s), obal: obalPreJadro(obaly[s.cesta]) }))
    const r = await skus<{ ulozene: number; chyby: { nazov: string; chyba: string }[] }>('zvuk_ulozit_znacky', zoznam, true)
    potvrdit = false
    if (!r) return
    if (r.chyby.length) toast(`Nepodarilo sa: ${r.chyby.map((c) => `${c.nazov} (${c.chyba})`).join(', ')}`, 'chyba')
    if (r.ulozene) {
      toast(`Značky uložené do ${pocet(r.ulozene, 'originálu', 'originálov', 'originálov')}.`, 'ok')
      const hotove = new Set(zoznam.map((z) => z.cesta))
      subory = subory.map((s) => (hotove.has(s.cesta) ? { ...s, znacky: znackySuboru(s) } : s))
      const nove = { ...upravene }
      for (const c of hotove) delete nove[c]
      upravene = nove
      const n2 = { ...nahlady }
      for (const c of hotove) delete n2[c]
      nahlady = n2
    }
  }

  // ---- prevod ----
  async function konvertovat() {
    if (!vybrane.length) return
    const n = await skus<number>(
      'zvuk_spustit',
      vybrane.map((s) => ({ cesta: s.cesta, koren: s.koren, znacky: znackySuboru(s), obal: obalPreJadro(obaly[s.cesta]) })),
      volby,
    )
    if (n == null) return
    toast(n ? `Konverzia zvuku: ${pocet(n, 'súbor', 'súbory', 'súborov')} v poradí.` : 'Tieto súbory sa už konvertujú.', 'ok')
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
  function vlozZastupne(m: string) {
    vzor = `${vzor}{${m}}`
  }

  // ---- texty ----
  const STAVY: Record<UlohaZvuku['stav'], string> = {
    caka: 'Čaká',
    bezi: 'Pracuje sa',
    hotovo: 'Hotovo',
    chyba: 'Nepodarilo sa',
    zrusene: 'Zrušené',
  }
  const kometaStav = (u: UlohaZvuku) =>
    u.stav === 'bezi' ? 'bezi' : u.stav === 'hotovo' ? 'hotovo' : u.stav === 'chyba' ? 'chyba' : 'caka'
  function popisHlasitosti(h: PrehladHlasitosti): string {
    if (h.zisk_skladby != null) {
      const casti = [`ReplayGain skladba ${lufs(h.zisk_skladby)} dB`, `album ${lufs(h.zisk_albumu)} dB`]
      if (h.pred != null) casti.push(`hlasitosť ${lufs(h.pred)} LUFS`)
      if (h.album != null) casti.push(`album ${lufs(h.album)} LUFS`)
      if (h.spicka != null) casti.push(`špička ${lufs(h.spicka)} dBTP`)
      return casti.join(' · ')
    }
    if (h.bez_zmeny === 'ticho') return 'Takmer ticho – hlasitosť bez zmeny'
    if (h.bez_zmeny) return `Hlasitosť ${lufs(h.pred)} LUFS už sedí – zvuk bez úpravy`
    const casti = [`Hlasitosť ${lufs(h.pred)} → ${lufs(h.po)} LUFS`]
    if (h.album != null) casti.push(`album ${lufs(h.album)} LUFS`)
    if (h.spicka != null) casti.push(`špičky ${lufs(h.spicka)} dBTP`)
    if (h.obmedzenie > 0) casti.push(`obmedzovač ubral najhlasnejším miestam ${lufs(h.obmedzenie)} dB`)
    if (h.znizeny) casti.push('cieľ mierne znížený, aby sa zvuk neskreslil')
    return casti.join(' · ')
  }
  function hlavnyRiadok(s: SuborZvuku): string {
    const z = znackySuboru(s)
    if (!z.nazov && !z.interpret) return s.nazov
    return [z.cislo ? `${String(z.cislo).padStart(2, '0')}.` : '', z.interpret, z.interpret && z.nazov ? '–' : '', z.nazov]
      .filter(Boolean)
      .join(' ')
  }
  function albumRiadok(s: SuborZvuku): string {
    const z = znackySuboru(s)
    return [z.album ? `${z.album}${z.rok ? ` (${z.rok.slice(0, 4)})` : ''}` : '', z.zaner].filter(Boolean).join(' · ')
  }
  const POSTUPY: Record<NonNullable<PlanZvuku['postup']>, string> = {
    kopia: 'bez prekódovania',
    premux: 'bez prekódovania',
    prekodovat: 'prekóduje sa',
  }
  const prvyPlan = $derived(vybrane.map((s) => plan[s.cesta]).find((p) => p?.ciel))
  const naKopiu = $derived(vybrane.filter((s) => plan[s.cesta]?.postup && plan[s.cesta]?.postup !== 'prekodovat').length)
  const nasobok = (r: number | null) =>
    r ? `${r.toLocaleString('sk-SK', { maximumFractionDigits: r < 10 ? 1 : 0 })}× rýchlejšie ako prehrávanie` : ''
</script>

<div class="stranka">
  <header>
    <h1>Konverzia zvuku</h1>
    <p class="tlmene">
      Prevedie hudbu a iné zvukové súbory do MP3, AAC, Opus, FLAC a ďalších formátov – jeden súbor aj celé albumy
      v podpriečinkoch, viac naraz. Značky a obal sa zachovajú, súbory sa dajú pomenovať a roztriediť podľa značiek
      a hlasitosť zjednotiť cez ReplayGain alebo skutočnou úpravou podľa EBU R128.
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
    {/if}
  </header>

  {#if ulohy.length}
    <section class="plocha krok" aria-labelledby="hz-priebeh">
      <div class="zoznam-hlava">
        <h2 id="hz-priebeh">Priebeh konverzie zvuku</h2>
        {#if skoncene}
          <button class="tl tiche" onclick={() => skus('zvuk_vycistit')}>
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
                  onclick={() => skus('zvuk_zrusit', [u.id])}><Ikona meno="zavriet" velkost={16} /></button>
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
                {[u.text, u.podiel ? `${Math.round(u.podiel * 100)} %` : '', nasobok(u.rychlost)].filter(Boolean).join(' · ')}
              {:else if u.stav === 'hotovo'}
                {u.ciel?.split(/[\\/]/).pop()} – {u.text}.
                {velkost(u.velkost_pred)} → {velkost(u.velkost_po)}{u.trvalo ? `, za ${zostava(u.trvalo)}` : ''}
              {:else}
                {u.text}
              {/if}
            </span>
            {#if u.stav === 'hotovo' && u.hlasitost}
              <span class="male tlmene" aria-label="Hlasitosť {u.nazov}">{popisHlasitosti(u.hlasitost)}</span>
            {/if}
          </li>
        {/each}
      </ul>
      {#if bezi}
        <p class="male tlmene">
          Naraz sa spracúva {pocet(naraz || info?.jadra || 1, 'súbor', 'súbory', 'súborov')}. Kým konverzia beží, nechaj
          Kometu zapnutú.
        </p>
      {/if}
    </section>
  {/if}

  <section class="plocha krok" aria-labelledby="hz-subory">
    <h2 id="hz-subory"><span class="cislo">1</span> Vyber súbory</h2>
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
      <label class="skryte" for="zvuk-cesta">Cesta k zvukovému súboru alebo priečinku</label>
      <input
        id="zvuk-cesta"
        class="pole"
        bind:value={cesta}
        placeholder="alebo vlož cestu k súboru či priečinku s hudbou"
        autocomplete="off"
        spellcheck="false"
      />
      <button class="tl" type="submit" disabled={nacitava || !cesta.trim()}>Načítať</button>
    </form>
    {#if nacitava}
      <p class="male tlmene" role="status">Čítam súbory a značky…</p>
    {/if}

    {#if subory.length}
      <div class="zoznam-hlava">
        <span class="male tlmene">
          {pocet(subory.length, 'súbor', 'súbory', 'súborov')}, označené {oznaceneSubory.length}
        </span>
        <span class="akcie">
          <button class="tl tiche" onclick={() => (oznacene = new Set(platne.map((s) => s.cesta)))}>Označiť všetky</button>
          <button class="tl tiche" onclick={() => (oznacene = new Set())}>Zrušiť výber</button>
          <button class="tl tiche" onclick={vycistitZoznam}><Ikona meno="vycistit" velkost={16} /> Vyčistiť zoznam</button>
        </span>
      </div>
      <ul class="subory" aria-label="Zvukové súbory">
        {#each subory as s (s.cesta)}
          {@const z = znackySuboru(s)}
          {@const p = plan[s.cesta]}
          {@const obr = obrazokSuboru(s)}
          <li class:chyba={!!s.chyba || !!p?.chyba}>
            <input
              type="checkbox"
              checked={oznacene.has(s.cesta)}
              disabled={!!s.chyba}
              onchange={() => prepni(s.cesta)}
              aria-label="Vybrať {s.nazov}"
            />
            <div class="obal" use:nahladObalu={s.cesta} title={s.obal === 'priecinok' ? 'Obal z priečinka' : ''}>
              {#if obr}
                <img src={obr} alt="Obal {s.nazov}" />
              {:else}
                <Ikona meno="hudba" velkost={20} />
              {/if}
            </div>
            <div class="subor-text">
              <div class="subor-nazov">
                <strong class="vyber-text" title={s.cesta}>{hlavnyRiadok(s)}</strong>
                {#if upravene[s.cesta] || obaly[s.cesta]}<span class="znacka male">upravené</span>{/if}
              </div>
              {#if s.chyba}
                <span class="male chyba-text">{s.nazov}: {s.chyba}</span>
              {:else}
                {#if albumRiadok(s)}<span class="male">{albumRiadok(s)}</span>{/if}
                <span class="male tlmene">
                  {[s.format, dlzka(s.trvanie), velkost(s.velkost), s.priecinok ? `${s.priecinok}/${s.nazov}` : s.nazov]
                    .filter(Boolean)
                    .join(' · ')}
                </span>
                {#if p?.chyba}
                  <span class="male chyba-text">{p.chyba}</span>
                {:else if p?.ciel}
                  <span class="male ciel" title={p.ciel_cesta}>
                    → {p.ciel}{p.postup ? ` · ${POSTUPY[p.postup]}` : ''}
                  </span>
                {/if}
              {/if}
            </div>
            {#if !s.chyba}
              <button
                class="tl ikona"
                title="Upraviť značky"
                aria-label="Upraviť značky {s.nazov}"
                aria-expanded={otvoreny === s.cesta}
                onclick={() => (otvoreny = otvoreny === s.cesta ? null : s.cesta)}
              ><Ikona meno="upravit" velkost={16} /></button>
            {/if}
            {#if otvoreny === s.cesta}
              <div class="editor" role="group" aria-label="Značky {s.nazov}">
                {#each [['nazov', 'Názov'], ['interpret', 'Interpret'], ['interpret_albumu', 'Interpret albumu'], ['album', 'Album'], ['rok', 'Rok'], ['zaner', 'Žáner'], ['cislo', 'Číslo skladby'], ['skladieb', 'Skladieb'], ['disk', 'Disk']] as [k, t] (k)}
                  <label>
                    <span class="male">{t}</span>
                    <input
                      class="pole"
                      value={z[k as keyof Znacky] ?? ''}
                      inputmode={['cislo', 'skladieb', 'disk'].includes(k) ? 'numeric' : undefined}
                      onchange={(e) => textZnacky(s, k as keyof Znacky, e)}
                    />
                  </label>
                {/each}
                {#if s.replaygain}
                  <p class="male tlmene sirka">
                    Súbor už má ReplayGain: skladba {lufs(s.replaygain.skladba)} dB{s.replaygain.album != null
                      ? `, album ${lufs(s.replaygain.album)} dB`
                      : ''}.
                  </p>
                {/if}
              </div>
            {/if}
          </li>
        {/each}
      </ul>

      <details class="hromadne">
        <summary>Značky a obal vybraných ({oznaceneSubory.length})</summary>
        <div class="editor">
          {#each POLIA_HROMADNE as pole (pole.k)}
            {@const s = spolocna(pole.k)}
            <label>
              <span class="male">{pole.text}</span>
              <input
                class="pole"
                value={hromadne[pole.k] ?? s ?? ''}
                placeholder={s == null ? 'rôzne – ostane' : ''}
                oninput={(e) => (hromadne = { ...hromadne, [pole.k]: (e.currentTarget as HTMLInputElement).value })}
              />
            </label>
          {/each}
        </div>
        <div class="akcie">
          <button class="tl" onclick={pouzitHromadne} disabled={!oznaceneSubory.length || !Object.keys(hromadne).length}>
            Použiť na vybrané
          </button>
          <button class="tl tiche" onclick={ocislovat} disabled={!oznaceneSubory.length}>Očíslovať podľa poradia</button>
        </div>
        <form class="cesta" onsubmit={(e) => (e.preventDefault(), zNazvu())}>
          <label class="male" for="vzor-nazvu">Značky z názvu súboru</label>
          <input id="vzor-nazvu" class="pole" bind:value={vzorNazvu} spellcheck="false" />
          <button class="tl tiche" type="submit" disabled={!oznaceneSubory.length}>Prečítať z názvov</button>
        </form>
        <p class="male tlmene">
          Napríklad <code>{'{cislo} - {interpret} - {nazov}'}</code> pre „03 - Interpret - Skladba.flac“; s lomkou aj z
          priečinkov: <code>{'{interpret}/{album}/{cislo} {nazov}'}</code>.
        </p>
        <div class="akcie">
          <button class="tl tiche" onclick={obalZoSuboru} disabled={!oznaceneSubory.length}>
            <Ikona meno="obrazok" velkost={16} /> Obal zo súboru…
          </button>
          <button class="tl tiche" onclick={() => nastavObal('zachovat')} disabled={!oznaceneSubory.length}>
            Pôvodný obal (alebo cover.jpg z priečinka)
          </button>
          <button class="tl tiche" onclick={() => nastavObal('odstranit')} disabled={!oznaceneSubory.length}>Bez obalu</button>
        </div>
        <div class="originaly">
          {#if !potvrdit}
            <button class="tl tiche" onclick={() => (potvrdit = true)} disabled={!oznaceneSubory.length}>
              Uložiť značky do originálov…
            </button>
            <span class="male tlmene">Bez prevodu – zapíše upravené značky a obal priamo do vybraných súborov.</span>
          {:else}
            <div class="potvrdenie" role="alertdialog" aria-label="Potvrdenie uloženia do originálov">
              <p class="male">
                <strong>Prepísať značky v {pocet(oznaceneSubory.length, 'originálnom súbore', 'originálnych súboroch', 'originálnych súboroch')}?</strong>
                Zvuk sa nezmení, ale pôvodné značky a obal sa nahradia upravenými a vrátiť sa to nedá.
              </p>
              <span class="akcie">
                <button class="tl hlavne" onclick={ulozitDoOriginalov}>Áno, uložiť do originálov</button>
                <button class="tl tiche" onclick={() => (potvrdit = false)}>Zrušiť</button>
              </span>
            </div>
          {/if}
        </div>
      </details>
    {/if}
  </section>

  <section class="plocha krok" aria-labelledby="hz-format">
    <h2 id="hz-format"><span class="cislo">2</span> Formát a kvalita</h2>
    <div class="profily" role="radiogroup" aria-labelledby="hz-format">
      {#each FORMATY as f (f.id)}
        {@const chyba = chybaKodera(f)}
        <label class="profil" class:aktivny={format === f.id}>
          <input type="radio" name="format-zvuku" value={f.id} bind:group={format} disabled={chyba} />
          <strong>{f.nazov}</strong>
          <span class="male format">{f.format}</span>
          <span class="male tlmene">{chyba ? 'Tento FFmpeg nemá kodér – zvoľ napríklad AAC.' : f.popis}</span>
        </label>
      {/each}
    </div>
    {#if chybaKodera(formatInfo)}
      <p class="male chyba-text" role="alert">
        Tento FFmpeg nemá kodér {formatInfo.nazov}. Súbory už vo formáte {formatInfo.nazov} sa len skopírujú, ostatné
        zvoľ do iného formátu (napríklad AAC) alebo doinštaluj FFmpeg v Nastaveniach.
      </p>
    {/if}
    <div class="volby">
      {#if format === 'mp3'}
        <label><span class="male">Kvalita MP3 (LAME)</span>
          <select class="vyber" bind:value={mp3}>
            {#each MP3_KVALITY as k (k.id)}<option value={k.id}>{k.text}</option>{/each}
          </select>
        </label>
      {:else if format === 'aac'}
        <label><span class="male">Rýchlosť AAC</span>
          <select class="vyber" bind:value={aac}>
            {#each [320, 256, 192, 160, 128] as k (k)}<option value={k}>{k} kb/s{k === 256 ? ' (odporúčané)' : ''}</option>{/each}
          </select>
        </label>
      {:else if format === 'opus'}
        <label><span class="male">Rýchlosť Opus (VBR, stereo)</span>
          <select class="vyber" bind:value={opus}>
            {#each [256, 192, 160, 128, 96, 64] as k (k)}<option value={k}>{k} kb/s{k === 128 ? ' (odporúčané)' : ''}</option>{/each}
          </select>
        </label>
      {:else if format === 'vorbis'}
        <label><span class="male">Kvalita Ogg Vorbis</span>
          <select class="vyber" bind:value={vorbis}>
            {#each [[10, 500], [9, 320], [8, 256], [7, 224], [6, 192], [5, 160], [4, 128], [3, 112]] as [q, k] (q)}
              <option value={q}>q{q} – ≈ {k} kb/s{q === 6 ? ' (odporúčané)' : ''}</option>
            {/each}
          </select>
        </label>
      {:else if format === 'wma'}
        <label><span class="male">Rýchlosť WMA</span>
          <select class="vyber" bind:value={wma}>
            {#each [320, 256, 192, 160, 128] as k (k)}<option value={k}>{k} kb/s{k === 192 ? ' (odporúčané)' : ''}</option>{/each}
          </select>
        </label>
      {:else if format === 'flac'}
        <label><span class="male">Úroveň kompresie FLAC</span>
          <select class="vyber" bind:value={flac}>
            {#each [8, 7, 6, 5, 4, 3, 2, 1, 0] as k (k)}
              <option value={k}>{k}{k === 8 ? ' – najmenší súbor' : k === 5 ? ' (odporúčané)' : k === 0 ? ' – najrýchlejšie' : ''}</option>
            {/each}
          </select>
        </label>
      {:else if format === 'wav'}
        <label><span class="male">Bitová hĺbka WAV</span>
          <select class="vyber" bind:value={hlbka}>
            <option value={0}>Ako originál (16 alebo 24 bit)</option>
            <option value={16}>16 bit – kvalita CD</option>
            <option value={24}>24 bit – na strih</option>
          </select>
        </label>
      {/if}
    </div>
    <p class="male tlmene vysvetlenie-formatu">{VYSVETLENIE[format]}</p>
    <details>
      <summary class="male">Rozšírené: frekvencia, kanály, bitová hĺbka</summary>
      <div class="volby rozsirene">
        <label><span class="male">Vzorkovacia frekvencia</span>
          <select class="vyber" bind:value={frekvencia} disabled={format === 'opus'}>
            <option value={0}>{format === 'opus' ? '48 kHz (Opus)' : 'Ako originál'}</option>
            <option value={44100}>44,1 kHz – CD</option>
            <option value={48000}>48 kHz – video</option>
            {#if bezstratovy}
              <option value={88200}>88,2 kHz</option>
              <option value={96000}>96 kHz</option>
            {/if}
          </select>
        </label>
        <label><span class="male">Kanály</span>
          <select class="vyber" bind:value={kanaly}>
            <option value={0}>Ako originál{format === 'mp3' || format === 'wma' ? ' (najviac stereo)' : ''}</option>
            <option value={2}>Stereo</option>
            <option value={1}>Mono</option>
          </select>
        </label>
        {#if format === 'flac' || format === 'alac'}
          <label><span class="male">Bitová hĺbka</span>
            <select class="vyber" bind:value={hlbka}>
              <option value={0}>Ako originál</option>
              <option value={16}>16 bit</option>
              <option value={24}>24 bit</option>
            </select>
          </label>
        {/if}
      </div>
      <p class="male tlmene">
        Stratové formáty majú najviac 48 kHz (88,2 kHz sa zmení na 44,1 kHz, 96 kHz na 48 kHz). Pri znížení bitovej
        hĺbky sa pridá dithering. Súbor, ktorý už je v cieľovom formáte a zvuk netreba meniť, sa neprekóduje –
        skopíruje sa a zmenia sa len značky.
      </p>
    </details>
  </section>

  <section class="plocha krok" aria-labelledby="hz-mena">
    <h2 id="hz-mena"><span class="cislo">3</span> Pomenovanie a priečinky</h2>
    <div class="profily dve" role="radiogroup" aria-labelledby="hz-mena">
      <label class="profil" class:aktivny={pomenovanie === 'struktura'}>
        <input type="radio" name="pomenovanie" value="struktura" bind:group={pomenovanie} />
        <strong>Ako zdroj</strong>
        <span class="male format">mená a priečinky ostanú</span>
        <span class="male tlmene">Rovnaké mená súborov a štruktúra priečinkov ako pri origináloch.</span>
      </label>
      <label class="profil" class:aktivny={pomenovanie === 'vzor'}>
        <input type="radio" name="pomenovanie" value="vzor" bind:group={pomenovanie} />
        <strong>Podľa značiek</strong>
        <span class="male format">roztriedi do priečinkov</span>
        <span class="male tlmene">Napríklad Interpret/Album (rok)/01 - Skladba – podľa vzoru nižšie.</span>
      </label>
    </div>
    {#if pomenovanie === 'vzor'}
      <label class="sirka">
        <span class="male">Vzor mena (lomka oddeľuje priečinky)</span>
        <input class="pole" bind:value={vzor} spellcheck="false" aria-describedby="vzor-ukazka" />
      </label>
      <div class="zastupne" aria-label="Zástupné mená">
        {#each ZASTUPNE as m (m)}
          <button class="tl tiche male" onclick={() => vlozZastupne(m)}>{`{${m}}`}</button>
        {/each}
      </div>
      <p class="male" id="vzor-ukazka" role="status">
        {#if chybaVzoru}
          <span class="chyba-text">{chybaVzoru}</span>
        {:else if prvyPlan?.ciel}
          Ukážka: <strong class="vyber-text">{prvyPlan.ciel}</strong>
        {:else}
          <span class="tlmene">Ukážka sa zobrazí po výbere súborov.</span>
        {/if}
      </p>
      <p class="male tlmene">
        Chýbajúca značka dostane náhradu („Neznámy interpret“), prázdne zátvorky zmiznú. Znaky, ktoré Windows nedovolí
        (napríklad / : ? *), sa nahradia a rovnaké mená dostanú číslo.
      </p>
      <label class="volba">
        <input type="checkbox" bind:checked={bezDiakritiky} /> Mená bez diakritiky (pre autorádiá a staré prehrávače)
      </label>
    {/if}
    <div class="volby">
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
          Výsledky sa ukladajú do <strong class="vyber-text" title={info.priecinok}>{info.priecinok}</strong>
          <span class="tlmene">– rovnaký priečinok ako pri konverzii videa{pomenovanie === 'struktura'
              ? ', so štruktúrou priečinkov ako zdroj'
              : ''}.</span>
        </p>
        <span class="akcie">
          <button class="tl tiche" onclick={zmenitPriecinok}>Zmeniť…</button>
          <button class="tl tiche" onclick={() => skus('konverzia_priecinok_otvorit')}>Otvoriť</button>
        </span>
      </div>
    {/if}
    <label class="volba">
      <input type="checkbox" bind:checked={obalKVysledku} /> K výsledku uložiť aj obal ako cover.jpg
    </label>
    <label class="volba">
      <input type="checkbox" bind:checked={doKosa} />
      Originál po úspešnej konverzii dať do Koša (výsledok sa najprv skontroluje)
    </label>
  </section>

  <section class="plocha krok" aria-labelledby="hz-hlasitost">
    <h2 id="hz-hlasitost"><span class="cislo">4</span> Hlasitosť</h2>
    <div class="profily" role="radiogroup" aria-labelledby="hz-hlasitost">
      <label class="profil" class:aktivny={hlasitost === 'bez'}>
        <input type="radio" name="hlasitost-zvuku" value="bez" bind:group={hlasitost} />
        <strong>Bez zmeny</strong>
        <span class="male format">hlasitosť ostane</span>
        <span class="male tlmene">Zvuk ani značky hlasitosti sa nemenia (ReplayGain zo zdroja sa prenesie).</span>
      </label>
      <label class="profil" class:aktivny={hlasitost === 'replaygain'}>
        <input type="radio" name="hlasitost-zvuku" value="replaygain" bind:group={hlasitost} />
        <strong>ReplayGain</strong>
        <span class="male format">len značky · −18 LUFS</span>
        <span class="male tlmene">Zvuk ostane nedotknutý, prehrávač podľa značiek stíši či zosilní skladbu aj album.</span>
      </label>
      <label class="profil" class:aktivny={hlasitost === 'r128'}>
        <input type="radio" name="hlasitost-zvuku" value="r128" bind:group={hlasitost} />
        <strong>Upraviť zvuk</strong>
        <span class="male format">EBU R128</span>
        <span class="male tlmene">Hlasitosť sa skutočne zmení – hrá rovnako všade, aj v aute či v reproduktore.</span>
      </label>
    </div>
    {#if hlasitost === 'r128'}
      <div class="volby">
        <label><span class="male">Cieľová hlasitosť</span>
          <select class="vyber" bind:value={ciel}>
            {#each CIELE as c (c.id)}<option value={c.id}>{c.text}</option>{/each}
          </select>
        </label>
        {#if ciel === 'vlastna'}
          <label><span class="male">Vlastná hlasitosť (LUFS)</span>
            <input class="pole" type="number" min="-31" max="-9" step="0.5" value={vlastna}
              onchange={(e) => (vlastna = Number((e.currentTarget as HTMLInputElement).value))} />
          </label>
        {/if}
        <label><span class="male">Upraviť podľa</span>
          <select class="vyber" bind:value={album}>
            <option value={false}>Skladby – každá presne na cieľ</option>
            <option value={true}>Albumu – celý album jedným posunom</option>
          </select>
        </label>
      </div>
    {:else if hlasitost === 'replaygain'}
      <p class="male tlmene">
        Zapíšu sa hodnoty pre skladbu aj pre album (s presnou špičkou). Do Opus sa podľa normy zapíšu značky R128 voči −23
        LUFS.
      </p>
    {/if}
    <details class="vysvetlenie">
      <summary class="male">Čo zvoliť</summary>
      <div class="porovnanie">
        <div>
          <h3>ReplayGain</h3>
          <ul class="male">
            <li>Zvuk sa nemení – žiadne prekódovanie navyše, dá sa kedykoľvek vrátiť.</li>
            <li>Funguje len v prehrávačoch, ktoré ReplayGain poznajú: foobar2000, VLC, Kodi, Poweramp, mnohé ďalšie.</li>
            <li>Ideálne pre hudobnú zbierku v počítači či telefóne.</li>
          </ul>
        </div>
        <div>
          <h3>Úprava EBU R128</h3>
          <ul class="male">
            <li>Hlasitosť sa skutočne zmení – hrá rovnako všade, aj v aute, televízore či lacnom reproduktore.</li>
            <li>Stratové formáty (MP3, AAC…) sa kvôli tomu prekódujú; FLAC a WAV ostanú bezstratové.</li>
            <li>Ideálne pre USB kľúč do auta, mix na oslavu či pozadie videa.</li>
          </ul>
        </div>
        <div>
          <h3>Skladba alebo album</h3>
          <ul class="male">
            <li><strong>Skladba</strong>: každá je rovnako hlasná – hodí sa na náhodné prehrávanie a výbery rôznych interpretov.</li>
            <li>
              <strong>Album</strong>: celý album sa posunie o rovnakú hodnotu, takže tichá balada ostane tichšia ako hlasný
              refrén – ako to zamýšľal interpret. Hlasitosť albumu sa meria presne podľa normy nad celým albumom.
            </li>
          </ul>
        </div>
      </div>
    </details>
    <div class="pata">
      <label class="naraz">
        <span class="male">Naraz</span>
        <select class="vyber" bind:value={naraz}>
          <option value={0}>Podľa jadier ({info?.jadra ?? '…'})</option>
          {#each [1, 2, 3, 4, 6, 8] as n (n)}<option value={n}>{n}</option>{/each}
        </select>
      </label>
      <p class="male tlmene">
        {#if vybrane.length}
          {pocet(vybrane.length, 'súbor', 'súbory', 'súborov')} → {formatInfo.nazov}{naKopiu
            ? ` (${naKopiu} bez prekódovania)`
            : ''}{hlasitost === 'replaygain'
            ? ', zapíše sa ReplayGain'
            : hlasitost === 'r128'
              ? `, hlasitosť na ${lufs(cielLufs)} LUFS${album ? ' podľa albumu' : ''}`
              : ''}.
        {:else}
          Najprv vyber súbory.
        {/if}
      </p>
      <button class="tl hlavne velke" onclick={konvertovat} disabled={!vybrane.length || !info?.ffmpeg}>
        <Ikona meno="hudba" velkost={18} /> Konvertovať{vybrane.length ? ` (${vybrane.length})` : ''}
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
    max-height: 520px;
    overflow: auto;
    list-style: none;
    padding: 0;
    margin: 0;
  }
  .subory > li {
    display: grid;
    grid-template-columns: auto 48px 1fr auto;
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
  .obal {
    display: grid;
    place-items: center;
    width: 48px;
    height: 48px;
    overflow: hidden;
    border-radius: 6px;
    background: var(--sunken);
    color: var(--ink-2);
  }
  .obal img {
    width: 100%;
    height: 100%;
    object-fit: cover;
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
  .znacka {
    padding: 0 var(--s1);
    border-radius: 4px;
    background: var(--accent-soft, var(--sunken));
    color: var(--accent-ink);
  }
  .ciel {
    color: var(--accent-ink);
    overflow-wrap: anywhere;
  }
  .chyba-text {
    color: var(--err);
  }
  .editor {
    grid-column: 2 / -1;
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(180px, 1fr));
    gap: var(--s2) var(--s3);
    padding: var(--s3);
    border-radius: var(--r-ctl);
    background: var(--sunken);
  }
  .hromadne .editor {
    margin: var(--s3) 0;
  }
  .editor label,
  .volby label,
  label.sirka {
    display: grid;
    gap: var(--s1);
  }
  .sirka {
    grid-column: 1 / -1;
  }
  .hromadne {
    display: grid;
    gap: var(--s3);
  }
  .hromadne[open] > :not(summary) {
    margin-top: var(--s2);
  }
  details summary {
    cursor: pointer;
    color: var(--accent-ink);
  }
  .originaly {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2) var(--s3);
  }
  .potvrdenie {
    display: grid;
    gap: var(--s2);
    padding: var(--s3) var(--s4);
    border-radius: var(--r-ctl);
    background: var(--warn-soft);
  }
  .potvrdenie p {
    margin: 0;
  }
  .profily {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(190px, 1fr));
    gap: var(--s2);
  }
  .profily.dve {
    grid-template-columns: repeat(auto-fit, minmax(260px, 1fr));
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
  .rozsirene {
    margin: var(--s3) 0;
  }
  .vysvetlenie-formatu {
    max-width: 80ch;
    margin: 0;
  }
  .zastupne {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s1);
  }
  .zastupne .tl {
    font-family: var(--mono, monospace);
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
  .porovnanie {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
    gap: var(--s4);
    margin-top: var(--s3);
  }
  .porovnanie h3 {
    margin: 0 0 var(--s1);
    font-size: var(--t-m, 1rem);
  }
  .porovnanie ul {
    margin: 0;
    padding-left: var(--s5);
    color: var(--ink-2);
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
  .naraz {
    display: inline-flex;
    align-items: center;
    gap: var(--s2);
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
  .ulohy > li.chyba .stav {
    color: var(--err);
  }
  .ulohy > li.hotovo .stav {
    color: var(--accent-ink);
  }
</style>
