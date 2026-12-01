<script lang="ts">
  import { onMount } from 'svelte'
  import { app, skus, toast } from '../lib/app.svelte'
  import { volaj } from '../lib/api'
  import { dlzka, lufs, pocet } from '../lib/format'
  import type { CitanieCd, DiskCd, MechanikaCd, SkladbaCitania, UlohaZvuku, VydanieMb, Znacky } from '../lib/typy'
  import Ikona from '../components/Ikona.svelte'
  import Kometa from '../components/Kometa.svelte'
  import { CIELE, FORMATY, MP3_KVALITY, VYSVETLENIE, type IdFormatu } from '../lib/zvuk'

  interface Info {
    ffmpeg: boolean
    priecinok: string
    ffmpeg_doinstalovatelny: boolean
    kodery: { mp3: boolean; opus: boolean; vorbis: boolean } | null
  }
  interface SkladbaOkna {
    cislo: number
    dlzka: number
    vybrana: boolean
    nazov: string
    interpret: string
  }
  type ObalCd = { mb: string } | { subor: string } | 'ziadny'

  const ZASTUPNE = ['interpret', 'interpret_albumu', 'album', 'rok', 'zaner', 'cislo', 'disk', 'nazov']

  // voľby si okno pamätá
  const ULOZENE = 'kometa-hudobne-cd'
  const predvolene = {
    format: 'flac' as IdFormatu,
    mp3: 'v2',
    aac: 256,
    opus: 128,
    vorbis: 6,
    wma: 192,
    flac: 5,
    vzor: '{interpret_albumu}/{album} ({rok})/{cislo} - {nazov}',
    bez_diakritiky: false,
    obal_k_vysledku: true,
    hlasitost: 'bez',
    ciel: '-16',
    vlastna: -16,
    album: true,
    presne: true,
    vysunut: true,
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
  let vzor = $state<string>(zac.vzor)
  let bezDiakritiky = $state<boolean>(zac.bez_diakritiky)
  let obalKVysledku = $state<boolean>(zac.obal_k_vysledku)
  let hlasitost = $state<string>(zac.hlasitost)
  let ciel = $state<string>(zac.ciel)
  let vlastna = $state<number>(zac.vlastna)
  let albumR128 = $state<boolean>(zac.album)
  let presne = $state<boolean>(zac.presne)
  let vysunut = $state<boolean>(zac.vysunut)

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
    hlbka: 0,
    frekvencia: 0,
    kanaly: 0,
    pomenovanie: 'vzor',
    vzor,
    bez_diakritiky: bezDiakritiky,
    kam: 'priecinok',
    do_kosa: false,
    obal_k_vysledku: obalKVysledku,
    hlasitost,
    ciel: cielLufs,
    album: albumR128,
    naraz: 0,
  })
  $effect(() => {
    try {
      localStorage.setItem(ULOZENE, JSON.stringify({ ...volby, ciel, vlastna, presne, vysunut }))
    } catch {
      /* bez pamäte */
    }
  })

  let info = $state<Info | null>(null)
  let mechaniky = $state<MechanikaCd[]>([])
  let vybrana = $state('')
  let hlada = $state(false)
  let nacitava = $state(false)
  let disk = $state<DiskCd | null>(null)
  let vydanie = $state(0)
  let skladby = $state<SkladbaOkna[]>([])
  let albumZ = $state({ interpret_albumu: '', album: '', rok: '', zaner: '', disk: '', diskov: '' })
  let obal = $state<ObalCd>('ziadny')
  let nahladObalu = $state<string | null>(null)

  const citanie = $derived<CitanieCd | null>(app.stav?.cd?.citanie ?? null)
  const cita = $derived(!!citanie && ['cita', 'konvertuje'].includes(citanie.stav))
  const ulohy = $derived<Record<string, UlohaZvuku>>(
    Object.fromEntries((app.stav?.zvuk?.ulohy ?? []).map((u) => [u.id, u])),
  )
  const mechanika = $derived(mechaniky.find((m) => m.cesta === vybrana) ?? null)
  const vybrane = $derived(skladby.filter((s) => s.vybrana))
  const formatInfo = $derived(FORMATY.find((f) => f.id === format)!)
  const vydania = $derived<VydanieMb[]>(disk?.vydania ?? [])

  function chybaKodera(f: (typeof FORMATY)[number]): boolean {
    return !!(f.koder && info?.kodery && !info.kodery[f.koder])
  }

  async function nacitatInfo() {
    info = (await skus<Info>('zvuk_info')) ?? info
  }

  // ---- mechaniky a disk ----
  async function obnovit(ticho = false) {
    if (hlada || nacitava) return
    hlada = true
    const r = ticho
      ? await volaj<{ mechaniky: MechanikaCd[]; cita: boolean }>('cd_mechaniky').catch(() => null)
      : await skus<{ mechaniky: MechanikaCd[]; cita: boolean }>('cd_mechaniky')
    hlada = false
    if (!r || r.cita) return
    mechaniky = r.mechaniky
    if (!mechaniky.some((m) => m.cesta === vybrana)) {
      vybrana = (mechaniky.find((m) => m.stav === 'hudobne') ?? mechaniky[0])?.cesta ?? ''
    }
    const m = mechaniky.find((x) => x.cesta === vybrana)
    if (m?.stav === 'hudobne') {
      // nový disk – hneď sa načíta a vyhľadá v MusicBrainz
      if (!disk || disk.mechanika !== m.cesta || disk.disc_id !== m.disc_id) await nacitatDisk()
    } else {
      disk = null
      skladby = []
    }
  }

  async function nacitatDisk() {
    if (!vybrana) return
    nacitava = true
    const r = await skus<DiskCd>('cd_nacitaj', vybrana)
    nacitava = false
    if (!r) return
    disk = r
    skladby = r.disk.skladby.map((s) => ({
      cislo: s.cislo,
      dlzka: s.dlzka,
      vybrana: true,
      nazov: '',
      interpret: '',
    }))
    pouzitVydanie(0)
  }

  function pouzitVydanie(i: number) {
    vydanie = i
    const v = disk?.vydania[i]
    if (!v) {
      albumZ = { interpret_albumu: '', album: '', rok: '', zaner: '', disk: '', diskov: '' }
      skladby = skladby.map((s, j) => ({ ...s, nazov: `Skladba ${j + 1}`, interpret: '' }))
      obal = 'ziadny'
      nahladObalu = null
      return
    }
    albumZ = {
      interpret_albumu: v.interpret_albumu,
      album: v.album,
      rok: v.rok,
      zaner: v.zaner,
      disk: v.diskov > 1 ? String(v.disk) : '',
      diskov: v.diskov > 1 ? String(v.diskov) : '',
    }
    skladby = skladby.map((s, j) => {
      const t = v.skladby[j]
      return { ...s, nazov: t?.nazov || `Skladba ${j + 1}`, interpret: t && t.interpret !== v.interpret_albumu ? t.interpret : '' }
    })
    nahladObalu = null
    obal = v.obal ? { mb: v.id } : 'ziadny'
    if (v.obal) {
      const id = v.id
      skus<{ nahlad: string | null }>('cd_obal', id).then((r) => {
        if (typeof obal === 'object' && 'mb' in obal && obal.mb === id) {
          nahladObalu = r?.nahlad ?? null
          if (!r?.nahlad) obal = 'ziadny'
        }
      })
    }
  }

  async function obalZoSuboru() {
    const r = await skus<{ cesta: string; nahlad: string | null } | null>('zvuk_obal_vybrat')
    if (!r) return
    obal = { subor: r.cesta }
    nahladObalu = r.nahlad
  }

  async function vysunutCD() {
    if (!vybrana) return
    await skus('cd_vysunut', vybrana)
    disk = null
    skladby = []
    window.setTimeout(() => obnovit(true), 1500)
  }

  onMount(() => {
    nacitatInfo()
    obnovit()
    const t = window.setInterval(() => {
      if (!info?.ffmpeg) nacitatInfo()
      if (!cita && !document.hidden) obnovit(true)
    }, 5000)
    return () => clearInterval(t)
  })

  // ---- uloženie ----
  function cisloAlbumu(x: string): number | null {
    return x.trim() && Number(x) > 0 ? Math.round(Number(x)) : null
  }
  function znacky(s: SkladbaOkna, i: number): Znacky {
    const v = vydania[vydanie]
    return {
      interpret: s.interpret.trim() || albumZ.interpret_albumu.trim(),
      interpret_albumu: albumZ.interpret_albumu.trim(),
      album: albumZ.album.trim(),
      rok: albumZ.rok.trim(),
      zaner: albumZ.zaner.trim(),
      cislo: v?.skladby[i]?.cislo ?? i + 1,
      skladieb: skladby.length,
      disk: cisloAlbumu(albumZ.disk),
      diskov: cisloAlbumu(albumZ.diskov),
      nazov: s.nazov.trim(),
    }
  }
  async function ulozit() {
    if (!disk || !vybrane.length) return
    const zoznam = skladby
      .map((s, i) => ({ s, i }))
      .filter(({ s }) => s.vybrana)
      .map(({ s, i }) => ({ cislo: s.cislo, znacky: znacky(s, i) }))
    const ok = await skus('cd_spustit', disk.mechanika, zoznam, obal, volby, presne, vysunut)
    if (ok === null) return
    toast(`Čítam CD: ${pocet(zoznam.length, 'skladba', 'skladby', 'skladieb')}.`, 'ok')
  }

  async function zmenitPriecinok() {
    const p = await skus<string>('konverzia_priecinok_vybrat')
    if (p && info) info = { ...info, priecinok: p }
  }
  async function doinstalovat() {
    await skus('doinstalovat_ffmpeg')
    toast('Inštalujem FFmpeg – priebeh je v Nastaveniach, o chvíľu bude všetko pripravené.', 'info')
  }

  // ---- texty ----
  const STAVY_CITANIA: Record<CitanieCd['stav'], string> = {
    cita: 'Čítam CD',
    konvertuje: 'Ukladám skladby',
    hotovo: 'Hotovo',
    chyba: 'Nepodarilo sa',
    zrusene: 'Zrušené',
  }
  function stavSkladby(s: SkladbaCitania): string {
    const u = s.uloha ? ulohy[s.uloha] : null
    if (u) {
      if (u.stav === 'hotovo') return u.ciel ? `Uložená → ${u.ciel.split(/[\\/]/).pop()}` : 'Uložená'
      if (u.stav === 'chyba') return `Nepodarilo sa uložiť: ${u.text}`
      if (u.stav === 'zrusene') return 'Zrušené'
      if (u.stav === 'bezi') return `Ukladá sa${u.podiel ? ` · ${Math.round(u.podiel * 100)} %` : ''}`
      return 'Prečítaná, čaká na uloženie'
    }
    return {
      caka: 'Čaká',
      cita: 'Číta sa',
      overuje: 'Overuje sa (druhé čítanie)',
      precitana: 'Prečítaná',
      chyba: 'Nedá sa prečítať',
    }[s.stav]
  }
  function presnost(s: SkladbaCitania): string {
    const casti = []
    if (s.necitatelne) casti.push(`${s.necitatelne} nečitateľných miest nahradilo ticho (${dlzka(s.necitatelne / 75)})`)
    if (s.neiste) casti.push(`${dlzka(s.neiste / 75)} sa nedalo overiť – dve čítania sa nezhodli`)
    if (s.opravene) casti.push(`opravené úseky: ${s.opravene}`)
    return casti.join(' · ')
  }
  const kometaStav = (stav: CitanieCd['stav']) =>
    stav === 'hotovo' ? 'hotovo' : stav === 'chyba' ? 'chyba' : stav === 'zrusene' ? 'caka' : 'bezi'
  function popisVydania(v: VydanieMb): string {
    return [
      `${v.album} – ${v.interpret_albumu}`,
      [v.rok.slice(0, 4), v.krajina, v.diskov > 1 ? `CD ${v.disk}/${v.diskov}` : ''].filter(Boolean).join(', '),
      v.presne ? '' : 'podobný disk',
    ]
      .filter(Boolean)
      .join(' · ')
  }
  function vlozZastupne(m: string) {
    vzor = `${vzor}{${m}}`
  }
  const ulohaHotova = (s: SkladbaCitania) => (s.uloha ? ulohy[s.uloha] : null)
</script>

<div class="stranka">
  <header>
    <h1>Hudobné CD</h1>
    <p class="tlmene">
      Vlož hudobné CD – Kometa načíta skladby, v MusicBrainz nájde album, názvy skladieb a obal a uloží CD do FLAC,
      MP3 či iného formátu so značkami a roztriedené do priečinkov. Presné čítanie každú skladbu overí dvojitým
      čítaním. Chránené a šifrované disky Kometa nečíta.
    </p>
    {#if info && !info.ffmpeg}
      <div class="upozornenie" role="status">
        <Ikona meno="pozor" velkost={18} />
        <span>Na uloženie skladieb treba FFmpeg.</span>
        {#if info.ffmpeg_doinstalovatelny}
          <button class="tl hlavne" onclick={doinstalovat}>Doinštalovať FFmpeg</button>
        {:else}
          <span class="tlmene">V macOS ho nainštaluj cez Homebrew: <code>brew install ffmpeg</code></span>
        {/if}
      </div>
    {/if}
  </header>

  {#if citanie}
    <section class="plocha krok" aria-labelledby="cd-priebeh">
      <div class="zoznam-hlava">
        <h2 id="cd-priebeh">{STAVY_CITANIA[citanie.stav]}{citanie.album ? ` – ${citanie.album}` : ''}</h2>
        {#if cita}
          <button class="tl" onclick={() => skus('cd_zrusit')}><Ikona meno="zavriet" velkost={16} /> Zrušiť</button>
        {:else}
          <button class="tl tiche" onclick={() => skus('cd_vycistit')}>
            <Ikona meno="vycistit" velkost={16} /> Vyčistiť
          </button>
        {/if}
      </div>
      <Kometa
        hodnota={citanie.stav === 'hotovo' ? 1 : citanie.podiel || null}
        stav={kometaStav(citanie.stav)}
        popis="Priebeh čítania CD"
      />
      <p class="male cisla" class:chyba-text={citanie.stav === 'chyba'} role="status">
        {[
          citanie.text,
          citanie.stav === 'cita' && citanie.podiel ? `${Math.round(citanie.podiel * 100)} %` : '',
          citanie.stav === 'cita' && citanie.rychlost
            ? `${citanie.rychlost.toLocaleString('sk-SK', { maximumFractionDigits: 1 })}× rýchlosť prehrávania`
            : '',
          citanie.stav === 'cita' ? (citanie.presne ? 'presné čítanie' : 'rýchle čítanie') : '',
        ]
          .filter(Boolean)
          .join(' · ')}
      </p>
      <ul class="ulohy" aria-label="Skladby z CD">
        {#each citanie.skladby as s (s.cislo)}
          {@const u = ulohaHotova(s)}
          <li class={u?.stav ?? s.stav}>
            <div class="uloha-hlava">
              <strong class="vyber-text">{String(s.cislo).padStart(2, '0')}. {s.nazov}</strong>
              <span class="male stav">{stavSkladby(s)}</span>
              {#if u?.stav === 'hotovo' && u.ciel}
                <button class="tl ikona" title="Ukázať v priečinku" aria-label="Ukázať skladbu {s.cislo} v priečinku"
                  onclick={() => skus('otvorit_subor', u.ciel)}><Ikona meno="priecinok" velkost={16} /></button>
              {/if}
            </div>
            {#if s.stav === 'cita' || s.stav === 'overuje'}
              <Kometa hodnota={s.podiel || null} stav="bezi" popis="Čítanie skladby {s.cislo}" />
            {/if}
            {#if presnost(s)}
              <span class="male upozornenie-text" aria-label="Presnosť skladby {s.cislo}">{presnost(s)}</span>
            {/if}
            {#if u?.stav === 'hotovo' && u.hlasitost?.zisk_skladby != null}
              <span class="male tlmene">
                ReplayGain skladba {lufs(u.hlasitost.zisk_skladby)} dB, album {lufs(u.hlasitost.zisk_albumu)} dB
              </span>
            {/if}
          </li>
        {/each}
      </ul>
      {#if cita}
        <p class="male tlmene">Kým sa číta, nechaj CD v mechanike a Kometu zapnutú.</p>
      {/if}
    </section>
  {/if}

  <section class="plocha krok" aria-labelledby="cd-disk">
    <h2 id="cd-disk"><span class="cislo">1</span> Disk</h2>
    <div class="mechanika">
      {#if mechaniky.length > 1}
        <label class="male">
          Mechanika
          <select class="vyber" bind:value={vybrana} onchange={() => ((disk = null), obnovit())} disabled={cita}>
            {#each mechaniky as m (m.cesta)}<option value={m.cesta}>{m.nazov}</option>{/each}
          </select>
        </label>
      {:else if mechanika}
        <strong>{mechanika.nazov}</strong>
      {/if}
      <span class="akcie">
        <button class="tl tiche" onclick={() => obnovit()} disabled={hlada || nacitava || cita}>
          <Ikona meno="znova" velkost={16} /> Obnoviť
        </button>
        {#if mechanika && mechanika.stav !== 'chyba'}
          <button class="tl tiche" onclick={vysunutCD} disabled={cita}>Vysunúť CD</button>
        {/if}
      </span>
    </div>
    {#if hlada && !mechaniky.length}
      <p class="male tlmene" role="status">Hľadám mechaniky…</p>
    {:else if !mechaniky.length}
      <p class="male" role="status">Nenašiel som žiadnu mechaniku CD/DVD. Pripoj ju a klikni na Obnoviť.</p>
    {:else if mechanika && mechanika.stav !== 'hudobne'}
      <p class="male" class:chyba-text={mechanika.stav !== 'prazdna'} role="status">{mechanika.text}</p>
    {:else if nacitava}
      <p class="male tlmene" role="status">Načítavam disk a hľadám album v MusicBrainz…</p>
    {/if}

    {#if disk}
      <div class="album">
        <div class="velky-obal">
          {#if nahladObalu}
            <img src={nahladObalu} alt="Obal albumu" />
          {:else}
            <Ikona meno="cd" velkost={48} />
          {/if}
        </div>
        <div class="album-text">
          <p class="male tlmene">
            {pocet(disk.disk.skladby.length, 'skladba', 'skladby', 'skladieb')} · {dlzka(disk.disk.dlzka)}{disk.disk.datova
              ? ' · disk má aj dátovú časť (tá sa vynechá)'
              : ''}
          </p>
          {#if vydania.length > 1}
            <label class="sirka">
              <span class="male">Vydanie</span>
              <select class="vyber" value={vydanie} onchange={(e) => pouzitVydanie(Number((e.currentTarget as HTMLSelectElement).value))}>
                {#each vydania as v, i (v.id + i)}<option value={i}>{popisVydania(v)}</option>{/each}
              </select>
            </label>
          {:else if vydania.length === 1}
            <p class="male nalez">
              <Ikona meno="fajka" velkost={14} /> Nájdené v MusicBrainz{vydania[0].presne ? '' : ' (podobný disk – skontroluj názvy)'}.
            </p>
          {:else}
            <div class="upozornenie" role="status">
              <span class="male">
                {disk.chyba_mb ?? 'Album sa v MusicBrainz nenašiel.'} Názvy môžeš doplniť ručne{disk.chyba_mb
                  ? ''
                  : ', alebo disk pridaj do MusicBrainz – pomôžeš aj ostatným'}.
              </span>
              <span class="akcie">
                <button class="tl tiche" onclick={nacitatDisk} disabled={nacitava}>Hľadať znova</button>
                {#if !disk.chyba_mb}
                  <button class="tl tiche" onclick={() => skus('cd_pridat_do_musicbrainz', disk?.odkaz_pridat)}>
                    <Ikona meno="vonku" velkost={16} /> Pridať disk do MusicBrainz
                  </button>
                {/if}
              </span>
            </div>
          {/if}
          <div class="editor" role="group" aria-label="Album">
            {#each [['interpret_albumu', 'Interpret albumu'], ['album', 'Album'], ['rok', 'Rok'], ['zaner', 'Žáner'], ['disk', 'Disk'], ['diskov', 'Diskov']] as [k, t] (k)}
              <label>
                <span class="male">{t}</span>
                <input class="pole" bind:value={albumZ[k as keyof typeof albumZ]} />
              </label>
            {/each}
          </div>
          <div class="akcie">
            <button class="tl tiche" onclick={obalZoSuboru}><Ikona meno="obrazok" velkost={16} /> Obal zo súboru…</button>
            {#if obal !== 'ziadny'}
              <button class="tl tiche" onclick={() => ((obal = 'ziadny'), (nahladObalu = null))}>Bez obalu</button>
            {/if}
          </div>
        </div>
      </div>

      <div class="zoznam-hlava">
        <h3>Skladby</h3>
        <span class="akcie">
          <button class="tl tiche male" onclick={() => (skladby = skladby.map((s) => ({ ...s, vybrana: true })))}>Všetky</button>
          <button class="tl tiche male" onclick={() => (skladby = skladby.map((s) => ({ ...s, vybrana: false })))}>Žiadna</button>
        </span>
      </div>
      <ul class="skladby" aria-label="Skladby na disku">
        {#each skladby as s, i (s.cislo)}
          <li>
            <input type="checkbox" bind:checked={skladby[i].vybrana} aria-label="Uložiť skladbu {s.cislo}" />
            <span class="cisla male">{String(s.cislo).padStart(2, '0')}</span>
            <input class="pole" bind:value={skladby[i].nazov} aria-label="Názov skladby {s.cislo}" />
            <input class="pole" bind:value={skladby[i].interpret} placeholder={albumZ.interpret_albumu || 'Interpret'}
              aria-label="Interpret skladby {s.cislo}" />
            <span class="cisla male tlmene">{dlzka(s.dlzka)}</span>
          </li>
        {/each}
      </ul>
    {/if}
  </section>

  <section class="plocha krok" aria-labelledby="cd-format">
    <h2 id="cd-format"><span class="cislo">2</span> Formát a kvalita</h2>
    <div class="profily" role="radiogroup" aria-labelledby="cd-format">
      {#each FORMATY as f (f.id)}
        {@const chyba = chybaKodera(f)}
        <label class="profil" class:aktivny={format === f.id}>
          <input type="radio" name="format-cd" value={f.id} bind:group={format} disabled={chyba} />
          <strong>{f.nazov}</strong>
          <span class="male format">{f.format}</span>
          <span class="male tlmene">{chyba ? 'Tento FFmpeg nemá kodér – zvoľ iný formát.' : f.popis}</span>
        </label>
      {/each}
    </div>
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
      {/if}
    </div>
    <p class="male tlmene vysvetlenie-formatu">
      {format === 'wav' ? 'WAV je presná kópia CD bez kompresie a bez značiek v mnohých prehrávačoch.' : VYSVETLENIE[format]}
    </p>
  </section>

  <section class="plocha krok" aria-labelledby="cd-mena">
    <h2 id="cd-mena"><span class="cislo">3</span> Pomenovanie a priečinky</h2>
    <label class="sirka">
      <span class="male">Vzor mena (lomka oddeľuje priečinky)</span>
      <input class="pole" bind:value={vzor} spellcheck="false" />
    </label>
    <div class="zastupne" aria-label="Zástupné mená">
      {#each ZASTUPNE as m (m)}
        <button class="tl tiche male" onclick={() => vlozZastupne(m)}>{`{${m}}`}</button>
      {/each}
    </div>
    <label class="volba">
      <input type="checkbox" bind:checked={bezDiakritiky} /> Mená bez diakritiky (pre autorádiá a staré prehrávače)
    </label>
    {#if info?.priecinok}
      <div class="priecinok-konverzie">
        <Ikona meno="priecinok" velkost={18} />
        <p class="male">
          Skladby sa uložia do <strong class="vyber-text" title={info.priecinok}>{info.priecinok}</strong>
          <span class="tlmene">– rovnaký priečinok ako pri konverzii zvuku a videa.</span>
        </p>
        <span class="akcie">
          <button class="tl tiche" onclick={zmenitPriecinok}>Zmeniť…</button>
          <button class="tl tiche" onclick={() => skus('konverzia_priecinok_otvorit')}>Otvoriť</button>
        </span>
      </div>
    {/if}
    <label class="volba">
      <input type="checkbox" bind:checked={obalKVysledku} /> K skladbám uložiť aj obal ako cover.jpg
    </label>
  </section>

  <section class="plocha krok" aria-labelledby="cd-hlasitost">
    <h2 id="cd-hlasitost"><span class="cislo">4</span> Hlasitosť a čítanie</h2>
    <div class="volby">
      <label><span class="male">Hlasitosť</span>
        <select class="vyber" bind:value={hlasitost}>
          <option value="bez">Bez zmeny – presne ako na CD</option>
          <option value="replaygain">ReplayGain – len značky, zvuk ostane</option>
          <option value="r128">Upraviť zvuk podľa EBU R128</option>
        </select>
      </label>
      {#if hlasitost === 'r128'}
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
          <select class="vyber" bind:value={albumR128}>
            <option value={true}>Albumu – celé CD jedným posunom</option>
            <option value={false}>Skladby – každá presne na cieľ</option>
          </select>
        </label>
      {/if}
    </div>
    <div class="profily dve" role="radiogroup" aria-label="Čítanie">
      <label class="profil" class:aktivny={presne}>
        <input type="radio" name="citanie-cd" value={true} bind:group={presne} />
        <strong>Presné čítanie</strong>
        <span class="male format">dvakrát a porovnať</span>
        <span class="male tlmene">
          Každá skladba sa prečíta dvakrát; úseky, ktoré sa líšia, sa čítajú znova, kým sa zhodnú. Trvá asi dvakrát
          dlhšie. Odporúčané.
        </span>
      </label>
      <label class="profil" class:aktivny={!presne}>
        <input type="radio" name="citanie-cd" value={false} bind:group={presne} />
        <strong>Rýchle čítanie</strong>
        <span class="male format">jedno čítanie</span>
        <span class="male tlmene">Pri chybe sa miesto číta znova, ale skladby sa neoverujú. Na nové, čisté CD.</span>
      </label>
    </div>
    <label class="volba">
      <input type="checkbox" bind:checked={vysunut} /> Po prečítaní vysunúť CD
    </label>
    <div class="pata">
      <p class="male tlmene">
        {#if disk && vybrane.length}
          {pocet(vybrane.length, 'skladba', 'skladby', 'skladieb')} → {formatInfo.nazov}{hlasitost === 'replaygain'
            ? ', zapíše sa ReplayGain'
            : hlasitost === 'r128'
              ? `, hlasitosť na ${lufs(cielLufs)} LUFS`
              : ''}.
        {:else if disk}
          Vyber aspoň jednu skladbu.
        {:else}
          Najprv vlož hudobné CD.
        {/if}
      </p>
      <button class="tl hlavne" onclick={ulozit} disabled={!disk || !vybrane.length || cita || !info?.ffmpeg}>
        <Ikona meno="cd" velkost={18} /> Uložiť z CD ({vybrane.length})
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
  .krok h3 {
    margin: 0;
    font-size: var(--t-m, 1rem);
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
  .album {
    display: grid;
    grid-template-columns: 140px 1fr;
    gap: var(--s4);
    align-items: start;
  }
  .velky-obal {
    display: grid;
    place-items: center;
    width: 140px;
    height: 140px;
    overflow: hidden;
    border-radius: 8px;
    background: var(--sunken);
    color: var(--ink-2);
  }
  .velky-obal img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .album-text {
    display: grid;
    gap: var(--s2);
    min-width: 0;
  }
  .album-text p {
    margin: 0;
  }
  .nalez {
    display: flex;
    align-items: center;
    gap: var(--s1);
  }
  .editor {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(150px, 1fr));
    gap: var(--s2) var(--s3);
  }
  .editor label,
  .volby label,
  label.sirka {
    display: grid;
    gap: var(--s1);
  }
  .skladby,
  .ulohy {
    display: grid;
    gap: 2px;
    max-height: 560px;
    overflow: auto;
    list-style: none;
    padding: 0;
    margin: 0;
  }
  .skladby > li {
    display: grid;
    grid-template-columns: auto 2.2em 2fr 1fr auto;
    gap: var(--s2);
    align-items: center;
    padding: var(--s1) var(--s2);
    border-radius: var(--r-ctl);
  }
  .skladby > li:hover {
    background: var(--sunken);
  }
  .chyba-text {
    color: var(--err);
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
  @media (max-width: 640px) {
    .album {
      grid-template-columns: 1fr;
    }
  }
</style>
