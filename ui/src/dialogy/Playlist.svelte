<script lang="ts">
  import { volaj, ChybaJadra } from '../lib/api'
  import { app, skus, toast } from '../lib/app.svelte'
  import { datum, dlzka, pocet } from '../lib/format'
  import type { Kolekcia } from '../lib/typy'
  import Ikona from '../components/Ikona.svelte'
  import Kometa from '../components/Kometa.svelte'
  import Okno from '../components/Okno.svelte'
  import Prepinac from '../components/Prepinac.svelte'
  import Segment from '../components/Segment.svelte'
  import VolbaJazykov from '../components/VolbaJazykov.svelte'
  import { prioritaJazykov, popisNazvov, vzorka, type VolbyJazykov, type ZisteneJazyky } from '../lib/jazyky'
  import type { NazvyVidea } from '../lib/typy'

  let { url, jazyky: zaciatok = undefined }: { url: string; jazyky?: VolbyJazykov } = $props()

  // svelte-ignore state_referenced_locally
  let adresa = $state(url)
  let karta = $state<'videos' | 'shorts' | 'streams'>('videos')
  let data = $state<Kolekcia | null>(null)
  let nacitava = $state(false)
  let chyba = $state('')
  let hladat = $state('')
  let vybrane = $state(new Set<string>())
  let najnovsich = $state(10)
  let doPriecinka = $state(true)
  /** číslovanie súborov podľa poradia; predvolene podľa „Do vlastného priečinka“, kým ho nezmeníš */
  let cislovatRucne = $state<boolean | null>(null)
  const cislovanieMozne = $derived(!!data?.cislovanie?.druh)
  const cislovat = $derived(cislovanieMozne && (cislovatRucne ?? doPriecinka))
  const predpona = (c: number | undefined) =>
    cislovat && c ? `${String(c).padStart(data?.cislovanie?.sirka ?? 2, '0')}_` : ''
  // svelte-ignore state_referenced_locally
  let format = $state(zaciatok ? 'jazyky' : app.nastavenia?.dl_preset === 'jazyky' ? 'jazyky' : (app.nastavenia?.dl_preset ?? 'video'))
  /** formát, ku ktorému sa vráti vypnutie jazykových stôp */
  let bezJazykov = $state(app.nastavenia?.dl_preset && app.nastavenia.dl_preset !== 'jazyky' ? app.nastavenia.dl_preset : 'video')
  let zobrazit = $state(240)
  // jazyky z nastavení (karta Jazykové stopy si ich pamätá)
  const n = app.nastavenia
  // svelte-ignore state_referenced_locally
  let jazyky = $state<VolbyJazykov>(zaciatok ? { ...zaciatok, poradie: [...zaciatok.poradie], zvuky: { ...zaciatok.zvuky } } : {
    poradie: [...(app.init?.jazyky_poradie?.length ? app.init.jazyky_poradie : prioritaJazykov())],
    original: n?.include_original ?? true,
    zvuk: n?.audio_mode ?? 'oboje',
    zvuky: {},
    kontajner: n?.kontajner ?? 'mkv',
    kvalita: n?.max_height || 'Najlepšia',
    rezim: 'video',
    bez_jazykov: 'povodny',
    titulky: n?.titulky ?? 'vypnute',
    titulky_auto: n?.titulky_auto ?? false,
    titulky_jazyky: [...(n?.titulky_jazyky ?? ['cs', 'sk', 'en'])],
    titulky_original: n?.titulky_original ?? true,
    titulky_srt: n?.titulky_srt ?? false,
    titulky_iris: n?.titulky_iris ?? true,
  })
  const sJazykmi = $derived(format === 'jazyky')
  const youtube = $derived(/(^|\.|\/\/)(youtube\.com|youtu\.be)\//.test(adresa))
  let zistene = $state<ZisteneJazyky | null>(null)
  let zistuje = $state(0)

  function prepniJazyky(zapnut: boolean) {
    if (zapnut) {
      if (format !== 'jazyky') bezJazykov = format
      format = 'jazyky'
    } else format = bezJazykov
  }

  /** Jazyky vo vzorke vybraných videí (najviac 10, rovnomerne z celého výberu). */
  async function zistitJazyky() {
    if (!data || zistuje) return
    const urls = vzorka(
      data.entries.filter((e) => vybrane.has(e.url)).map((e) => e.url),
      10,
    )
    if (!urls.length) return
    zistuje = urls.length
    try {
      zistene = await volaj<ZisteneJazyky>('jazyky_zistit', urls)
    } catch (e) {
      toast(e instanceof ChybaJadra ? e.message : String(e), 'chyba')
    } finally {
      zistuje = 0
    }
  }

  // pri zapnutí jazykových stôp sa raz samo zistí, aké jazyky kanál má
  $effect(() => {
    if (sJazykmi && youtube && data && !zistene && !zistuje) zistitJazyky()
  })

  // názvy videí v jazyku podľa poradia: jadro k názvom v jazykoch doplní pôvodný názov (oEmbed)
  let zistujeNazvy = $state(false)
  let nazvyHotove = new Set<string>()
  let jazykKanalaPouzity = ''
  const jazykKanala = $derived.by(() => {
    const p = new Map<string, number>()
    for (const v of zistene?.videa ?? []) if (v.original) p.set(v.original, (p.get(v.original) ?? 0) + 1)
    return [...p.entries()].sort((a, b) => b[1] - a[1])[0]?.[0] ?? ''
  })

  async function doplnitNazvy(znova = false) {
    if (!data || !youtube || zistujeNazvy) return
    const d = data
    const chcem = d.entries
      .slice(0, zobrazit)
      .filter((e) => e.kandidati && Object.keys(e.kandidati).length && (znova || !nazvyHotove.has(e.id)))
    if (!chcem.length) return
    zistujeNazvy = true
    jazykKanalaPouzity = jazykKanala
    try {
      const r = await volaj<{ id: string; nazov: string; jazyk: string; povodny: string; nazvy: NazvyVidea }[]>(
        'nazvy_videi',
        chcem.map((e) => ({ id: e.id, kandidati: e.kandidati, nazvy: e.nazvy ?? null })),
        jazykKanala || null,
      )
      if (data !== d) return
      const podla = new Map(r.map((x) => [x.id, x]))
      for (const e of d.entries) {
        const x = podla.get(e.id)
        if (!x) continue
        nazvyHotove.add(e.id)
        if (x.nazov) e.title = x.nazov
        e.povodny = x.povodny
        e.jazyk = x.jazyk
        e.nazvy = x.nazvy
      }
    } catch {
      // názvy ostanú zo zoznamu; presne ich doplní sťahovanie
    } finally {
      zistujeNazvy = false
    }
  }

  $effect(() => {
    if (data && youtube && zobrazit) doplnitNazvy()
  })
  // keď vzorka ukáže pôvodný jazyk kanála, rozhodnúť znova (pôvodné názvy sú už v pamäti)
  $effect(() => {
    if (jazykKanala && jazykKanala !== jazykKanalaPouzity && data && !zistujeNazvy) doplnitNazvy(true)
  })

  const kanal = $derived(/youtube\.com\/(@|channel\/|c\/|user\/)/.test(adresa))
  const zoznam = $derived(
    (data?.entries ?? []).filter((e) => {
      const h = hladat.trim().toLowerCase()
      return !h || e.title.toLowerCase().includes(h) || (e.povodny ?? '').toLowerCase().includes(h)
    }),
  )
  const spolu = $derived((data?.entries ?? []).reduce((s, e) => s + (e.duration ?? 0), 0))

  async function nacitat() {
    if (!/^https?:\/\//.test(adresa.trim())) {
      chyba = 'Vlož odkaz na playlist alebo kanál.'
      return
    }
    nacitava = true
    chyba = ''
    data = null
    try {
      data = await volaj<Kolekcia>('kolekcia', adresa.trim(), karta)
      vybrane = new Set(data.entries.map((e) => e.url))
      zistene = null
      nazvyHotove = new Set()
      jazykKanalaPouzity = ''
    } catch (e) {
      chyba = e instanceof ChybaJadra ? e.message : String(e)
    } finally {
      nacitava = false
    }
  }

  $effect(() => {
    if (url) nacitat()
  })

  function prepni(u: string) {
    const s = new Set(vybrane)
    if (s.has(u)) s.delete(u)
    else s.add(u)
    vybrane = s
  }

  async function pridat() {
    if (!data) return
    const polozky = data.entries
      .filter((e) => vybrane.has(e.url))
      .map((e) => ({
        url: e.url,
        title: e.title,
        predpona: predpona(e.cislo),
        nazvy: e.nazvy
          ? $state.snapshot(e.nazvy)
          : e.kandidati
            ? { povodny: '', jazyk_originalu: jazykKanala, kandidati: $state.snapshot(e.kandidati) }
            : null,
      }))
    const r = await skus<{ pridane: number; uz_vo_fronte: number }>(
      'pridat_vybrane',
      polozky,
      format,
      doPriecinka ? data.title : '',
      sJazykmi ? $state.snapshot(jazyky) : null,
    )
    if (!r) return
    toast(`Pridané do sťahovania: ${pocet(r.pridane, 'video', 'videá', 'videí')}.`, 'ok')
    app.dialog = null
    app.stranka = 'stahovanie'
  }
</script>

<Okno
  nazov={data?.title ?? 'Playlist alebo kanál'}
  popis={data
    ? [data.uploader && data.uploader !== data.title ? data.uploader : '', pocet(data.entries.length, 'video', 'videá', 'videí'), spolu ? `spolu ${dlzka(spolu)}` : '']
        .filter(Boolean)
        .join(', ')
    : 'Vyber, ktoré videá stiahnuť.'}
  sirka={980}
  zavriet={() => (app.dialog = null)}
>
  <form
    class="adresa"
    onsubmit={(e) => {
      e.preventDefault()
      nacitat()
    }}
  >
    <label class="skryte" for="pl-url">Odkaz na playlist alebo kanál</label>
    <input id="pl-url" class="pole" bind:value={adresa} placeholder="https://www.youtube.com/playlist?list=… alebo …/@kanal" />
    <button class="tl" disabled={nacitava}>{nacitava ? 'Načítavam…' : 'Načítať'}</button>
  </form>

  {#if kanal}
    <div class="karty">
      <Segment
        popis="Časť kanála"
        bind:hodnota={karta}
        zmena={() => nacitat()}
        moznosti={[
          { id: 'videos', text: 'Videá' },
          { id: 'shorts', text: 'Shorts' },
          { id: 'streams', text: 'Naživo' },
        ]}
      />
    </div>
  {/if}

  {#if nacitava}
    <div class="stav"><Kometa hodnota={null} popis="Načítavam zoznam" /><p class="tlmene male">Načítavam zoznam videí – pri veľkom kanáli to chvíľu trvá…</p></div>
  {:else if chyba}
    <p class="chyba vyber-text"><Ikona meno="pozor" velkost={18} /> {chyba}</p>
  {:else if data}
    <div class="nastroje">
      <div class="hladat">
        <Ikona meno="hladat" velkost={17} />
        <label class="skryte" for="pl-hladat">Hľadať v názvoch</label>
        <input id="pl-hladat" class="pole" bind:value={hladat} placeholder="Hľadať v názvoch" />
      </div>
      <button class="tl tiche" onclick={() => (vybrane = new Set(zoznam.map((e) => e.url)))}>Všetky</button>
      <button class="tl tiche" onclick={() => (vybrane = new Set())}>Žiadne</button>
      <span class="najnovsie">
        <button class="tl tiche" onclick={() => (vybrane = new Set(zoznam.slice(0, najnovsich).map((e) => e.url)))}>
          Najnovších
        </button>
        <input class="pole cisla" type="number" min="1" max="9999" bind:value={najnovsich} aria-label="Počet najnovších videí" />
      </span>
    </div>

    {#if youtube}
      <p class="male tlmene nazvy-poradie" aria-live="polite">
        Názvy videí: {popisNazvov(app.nastavenia?.nazvy_jazyky)}{zistujeNazvy ? ' · zisťujem názvy…' : ''} ·
        <button
          class="odkaz"
          onclick={() => {
            app.dialog = null
            app.stranka = 'nastavenia'
          }}>Zmeniť</button
        >
      </p>
      <div class="jazyky-prepinac" class:on={sJazykmi}>
        <Prepinac
          nazov="S jazykovými stopami"
          zapnute={sJazykmi}
          popis="Každé video dostane vybrané jazyky zvuku (CZ, SK, EN…) spojené s obrazom do jedného súboru."
          zmena={prepniJazyky}
        />
      </div>
    {/if}
    {#if sJazykmi}
      <VolbaJazykov
        bind:volby={jazyky}
        {zistene}
        {zistuje}
        celkom={vybrane.size}
        zistit={youtube ? zistitJazyky : undefined}
      />
    {/if}

    <ul class="mriezka">
      {#each zoznam.slice(0, zobrazit) as e (e.url)}
        {@const on = vybrane.has(e.url)}
        <li>
          <button class="video" class:on aria-pressed={on} onclick={() => prepni(e.url)}>
            <span class="obr">
              {#if e.nahlad}<img src={e.nahlad} alt="" loading="lazy" referrerpolicy="no-referrer" />{/if}
              {#if e.duration}<span class="cas cisla">{dlzka(e.duration)}</span>{/if}
              <span class="znacka" aria-hidden="true">{#if on}<Ikona meno="fajka" velkost={14} hrubka={2.6} />{/if}</span>
            </span>
            {#if cislovat && e.cislo}<span class="cislo cisla">{predpona(e.cislo).slice(0, -1)}</span>{/if}
            <span class="nazov" title={e.povodny && e.povodny !== e.title ? `Pôvodný názov: ${e.povodny}` : undefined}>{e.title}</span>
            {#if e.date}<span class="male tlmene">{datum(e.date)}</span>{/if}
          </button>
        </li>
      {/each}
    </ul>
    {#if zoznam.length > zobrazit}
      <button class="tl dalsie" onclick={() => (zobrazit += 240)}>Zobraziť ďalšie ({zoznam.length - zobrazit})</button>
    {/if}
  {/if}

  {#snippet pata()}
    <Prepinac
      nazov="Do vlastného priečinka"
      bind:zapnute={doPriecinka}
      popis={data
        ? `Priečinok „${data.title}“${data.title_jazyk === '' && data.kanal ? ' (YouTube nemá názov kanála preložený)' : ''}`
        : undefined}
    />
    {#if data}
      <Prepinac
        nazov={data.cislovanie?.druh === 'playlist' ? 'Číslovať podľa poradia v playliste' : 'Číslovať podľa poradia zverejnenia'}
        zapnute={cislovat}
        zmena={(v) => (cislovatRucne = v)}
        zakazane={!cislovanieMozne}
        popis={cislovanieMozne
          ? data.cislovanie?.druh === 'playlist'
            ? '01_Názov… podľa poradia v playliste.'
            : '01_Názov… – 01 je najstaršie video, nové videá dostanú ďalšie čísla.'
          : `Nedá sa: ${data.cislovanie?.dovod ?? 'poradie nie je známe'}.`}
      />
    {/if}
    <span class="medzera"></span>
    {#if sJazykmi}
      <span class="format-jazyky"><Ikona meno="jazyky" velkost={16} /> S jazykovými stopami</span>
    {:else}
      <label class="skryte" for="pl-format">Formát</label>
      <select id="pl-format" class="vyber format" bind:value={format}>
        {#each (app.init?.formaty ?? []).filter((f) => f.id !== 'jazyky' || youtube) as f (f.id)}
          <option value={f.id}>{f.id === 'jazyky' ? 'Video s jazykovými stopami' : f.nazov}</option>
        {/each}
      </select>
    {/if}
    <button
      class="tl hlavne velke"
      disabled={!data || !vybrane.size || (sJazykmi && !jazyky.poradie.length && !jazyky.original)}
      onclick={pridat}
    >
      Stiahnuť {vybrane.size ? pocet(vybrane.size, 'video', 'videá', 'videí') : ''}
    </button>
  {/snippet}
</Okno>

<style>
  .adresa {
    display: flex;
    gap: var(--s2);
  }
  .karty {
    margin-top: var(--s3);
  }
  .stav {
    display: flex;
    flex-direction: column;
    gap: var(--s2);
    padding: var(--s8) 0;
  }
  .chyba {
    display: flex;
    gap: var(--s2);
    padding: var(--s5) 0;
    color: var(--err);
    font-weight: 600;
  }
  .nastroje {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s1);
    align-items: center;
    margin: var(--s4) 0 var(--s3);
  }
  .hladat {
    position: relative;
    flex: 1;
    min-width: 220px;
    color: var(--muted);
  }
  .hladat :global(svg) {
    position: absolute;
    left: 11px;
    top: 10px;
  }
  .hladat .pole {
    padding-left: 36px;
  }
  .najnovsie {
    display: inline-flex;
    align-items: center;
  }
  .najnovsie .pole {
    width: 76px;
  }
  .mriezka {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(176px, 1fr));
    gap: var(--s3);
  }
  .video {
    display: flex;
    flex-direction: column;
    gap: 4px;
    width: 100%;
    padding: 0;
    border: 0;
    background: none;
    color: var(--ink);
    text-align: left;
    cursor: pointer;
  }
  .obr {
    position: relative;
    display: block;
    aspect-ratio: 16 / 9;
    overflow: hidden;
    border-radius: 10px;
    background: var(--sunken);
    outline: 2px solid transparent;
    outline-offset: 2px;
    transition: outline-color 0.15s, opacity 0.15s;
  }
  .video:not(.on) .obr {
    opacity: 0.55;
  }
  .video.on .obr {
    outline-color: var(--accent);
  }
  .obr img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .cas {
    position: absolute;
    right: 5px;
    bottom: 5px;
    padding: 1px 5px;
    border-radius: 5px;
    background: oklch(15% 0.02 var(--h) / 0.78);
    color: oklch(98% 0 0);
    font-size: 11px;
    font-weight: 700;
  }
  .znacka {
    position: absolute;
    left: 6px;
    top: 6px;
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: 6px;
    border: 2px solid oklch(100% 0 0 / 0.9);
    background: oklch(15% 0.02 var(--h) / 0.35);
    color: var(--on-accent);
  }
  .on .znacka {
    border-color: var(--accent);
    background: var(--accent);
  }
  .nazov {
    display: -webkit-box;
    -webkit-line-clamp: 2;
    line-clamp: 2;
    -webkit-box-orient: vertical;
    overflow: hidden;
    font-size: var(--t-s);
    font-weight: 600;
    line-height: 1.35;
  }
  .dalsie {
    margin: var(--s4) auto 0;
    display: flex;
  }
  .medzera {
    flex: 1;
  }
  .cislo {
    font-size: var(--t-xs);
    font-weight: 700;
    color: var(--accent-ink);
  }
  .nazvy-poradie {
    margin: 0 0 var(--s2);
  }
  .odkaz {
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent-ink);
    font: inherit;
    text-decoration: underline;
    cursor: pointer;
  }
  .jazyky-prepinac {
    margin-top: var(--s3);
    padding: var(--s3) var(--s4);
    border-radius: var(--r-panel);
    background: var(--accent-soft);
  }
  .jazyky-prepinac.on {
    margin-bottom: calc(-1 * var(--s2));
  }
  .format-jazyky {
    display: inline-flex;
    align-items: center;
    gap: var(--s2);
    color: var(--accent-ink);
    font-weight: 600;
  }
  .format {
    width: 240px;
    height: 44px;
  }
</style>
