<script lang="ts">
  import { app, skus, toast } from '../lib/app.svelte'
  import { dlzka, rychlostText, velkost, zostava } from '../lib/format'
  import { ikonaZdroja } from '../lib/ikony'
  import type { Polozka } from '../lib/typy'
  import Ikona from '../components/Ikona.svelte'
  import Kometa from '../components/Kometa.svelte'
  import Menu from '../components/Menu.svelte'

  let {
    p,
    vybrana = false,
    prepni,
    vBaliku = false,
  }: { p: Polozka; vybrana?: boolean; prepni?: () => void; vBaliku?: boolean } = $props()
  let podrobnosti = $state(false)
  let noveHeslo = $state('')
  // heslo vopred (pred stiahnutím a rozbalením)
  let vopred = $state(false)
  let hesloVopred = $state('')
  const rozb = $derived(p.rozbalenie)
  // heslo má zmysel pri všetkom, čo ešte nie je hotové, a pri archívoch, ktoré čakajú na rozbalenie
  const mozeHeslo = $derived(p.stav !== 'hotovo' && p.stav !== 'rozbalene')

  async function zadatHeslo() {
    if (!noveHeslo) return
    await skus('zadat_heslo', p.id, noveHeslo)
    noveHeslo = ''
  }

  async function ulozitVopred(h: string) {
    const n = await skus<number>('nastavit_heslo', [p.id], h)
    if (n == null) return
    vopred = false
    hesloVopred = ''
    toast(h ? 'Heslo je uložené – použije sa pri stiahnutí aj rozbalení.' : 'Heslo je odstránené.', 'ok')
  }
  let bezObrazka = $state(false)

  const ULOZISKA = ['Webshare', 'Fastshare', 'Datoid']
  const formatNazov = $derived(
    p.format === 'subor' || ULOZISKA.includes(p.zdroj)
      ? 'Súbor'
      : (app.init?.formaty.find((f) => f.id === p.format)?.nazov ?? ''),
  )
  const podiel = $derived(p.podiel ?? (p.celkom ? p.hotovo / p.celkom : null))
  // šetrné sťahovanie: prestávka pred touto položkou (prvá čakajúca šetrná)
  const prestavka = $derived(
    p.setrne && p.stav === 'caka' && app.stav?.setrne_prestavka
      ? app.stav.polozky.find((x) => x.setrne && x.stav === 'caka')?.id === p.id
        ? app.stav.setrne_prestavka
        : 0
      : 0,
  )
  const kometaStav = $derived(
    p.stav === 'stahuje' ? 'bezi' : p.stav === 'pauza' ? 'pauza' : p.stav === 'chyba' ? 'chyba' : 'caka',
  )
  const velkostText = $derived.by(() => {
    if (p.stav === 'hotovo') return velkost(p.celkom || p.hotovo)
    if (p.podiel != null) return `${p.krok || 'Pripravujem'} (${Math.floor(p.podiel * 100)} %)`
    if (!p.hotovo && !p.celkom) return ''
    if (p.celkom) return `${velkost(p.hotovo)} z ${velkost(p.celkom)} (${Math.floor((podiel ?? 0) * 100)} %)`
    return velkost(p.hotovo)
  })

  /** Dôvod chýbajúcich titulkov; pri jednom dôvode pre všetky jazyky bez opakovania kódov. */
  function dovodTitulkov(x: Polozka): string {
    const d = x.titulky_dovod ?? ''
    const predpona = `${x.titulky_chybaju} – `
    return !d.includes('; ') && d.startsWith(predpona) ? d.slice(predpona.length) : d
  }

  // preklad titulkov IRIS: položka čaká na preklad – chránená pred hromadným mazaním
  const pr = $derived(p.preklad && p.preklad.stav !== 'zrusene' ? p.preklad : null)
  const chraneny = $derived(!!pr?.chraneny)
  const kodyPrekladu = $derived((pr?.jazyky ?? []).map((k) => k.toUpperCase()).join(', '))
  let potvrditZrusenie = $state(false)

  async function zrusitPreklad() {
    potvrditZrusenie = false
    const ok = await skus<boolean>('preklad_uloha_zrusit', p.id)
    if (ok)
      toast(
        pr?.vymena ? 'Výmena je zrušená.' : 'Preklad je zrušený. Video a titulky ostali v priečinku „2 Prekladá sa“.',
        'ok',
      )
  }

  async function kopirovat() {
    try {
      await navigator.clipboard.writeText(p.url)
      toast('Odkaz je skopírovaný.', 'ok')
    } catch {
      toast('Odkaz sa nepodarilo skopírovať.', 'chyba')
    }
  }
</script>

<article class="polozka {p.stav}" class:vybrana aria-label={p.nazov || p.url}>
  {#if prepni}
    <input
      type="checkbox"
      class="volba"
      checked={vybrana}
      onchange={prepni}
      aria-label="Označiť {p.nazov || p.url}"
    />
  {/if}
  <div class="nahlad" class:hotovo={p.stav === 'hotovo'}>
    {#if p.nahlad && !bezObrazka}
      <img src={p.nahlad} alt="" loading="lazy" referrerpolicy="no-referrer" onerror={() => (bezObrazka = true)} />
    {:else}
      <Ikona meno={ikonaZdroja(p.zdroj)} velkost={p.stav === 'hotovo' ? 18 : 22} />
    {/if}
    {#if p.dlzka && p.stav !== 'hotovo'}<span class="dlzka cisla">{dlzka(p.dlzka)}</span>{/if}
  </div>

  <div class="hlavne">
    <h3 title={p.nazov || p.url}>{p.nazov || p.url}</h3>
    <div class="meta">
      <span class="stitok" title={p.youtube ? 'Fronta YouTube – vlastné súbežné sťahovania' : undefined}>{p.zdroj}</span>
      {#if p.youtube && (p.stav === 'caka' || p.stav === 'stahuje')}
        <span class="fronta-yt" title="YouTube má vlastnú frontu – neblokuje ostatné sťahovania">fronta YouTube</span>
      {/if}
      {#if p.stav === 'hotovo' && p.subor && p.subor !== p.nazov}
        <span class="subor vyber-text" title={p.subor}>{p.subor}</span>
      {:else if p.jazyky && p.stav !== 'hotovo'}
        <span class="jazyky-stitok" title="Jazykové stopy">{p.jazyky}</span>
      {:else if formatNazov && p.stav !== 'hotovo'}
        <span>{formatNazov}</span>
      {/if}
      {#if velkostText}<span class="cisla">{velkostText}</span>{/if}
      {#if p.autor && p.stav !== 'hotovo'}<span class="autor">{p.autor}</span>{/if}
      {#if p.s_heslom && p.stav !== 'hotovo'}
        <span class="s-heslom" title="Heslo je zadané vopred"><Ikona meno="zamok" velkost={13} /> S heslom</span>
      {/if}
      {#if p.setrne && p.stav !== 'hotovo'}
        <span class="setrne" title="Šetrné sťahovanie: po jednej, pomalšie a s prestávkami">Šetrne</span>
      {/if}
    </div>
    {#if vopred}
      <form
        class="heslo"
        onsubmit={(e) => {
          e.preventDefault()
          if (hesloVopred.trim()) ulozitVopred(hesloVopred.trim())
        }}
      >
        <input
          class="pole"
          type="text"
          autocomplete="off"
          spellcheck="false"
          bind:value={hesloVopred}
          placeholder="Heslo k súboru alebo archívu"
          aria-label="Heslo k súboru alebo archívu"
        />
        <button class="tl hlavne" disabled={!hesloVopred.trim()}>Uložiť</button>
        {#if p.s_heslom}<button type="button" class="tl tiche" onclick={() => ulozitVopred('')}>Odstrániť</button>{/if}
      </form>
    {/if}
    {#if p.stav === 'stahuje' || p.stav === 'pauza' || p.stav === 'caka'}
      <div class="priebeh"><Kometa hodnota={podiel} stav={kometaStav} popis="Priebeh sťahovania" /></div>
    {:else if p.stav === 'chyba'}
      <p class="chyba vyber-text">{p.chyba}</p>
      {#if p.treba_heslo}
        <form
          class="heslo"
          onsubmit={(e) => {
            e.preventDefault()
            zadatHeslo()
          }}
        >
          <input class="pole" type="password" bind:value={noveHeslo} placeholder="Heslo k súboru" aria-label="Heslo k súboru" />
          <button class="tl hlavne" disabled={!noveHeslo}>Pokračovať</button>
        </form>
      {/if}
      {#if p.podrobnosti}
        <button class="viac" onclick={() => (podrobnosti = !podrobnosti)} aria-expanded={podrobnosti}>
          {podrobnosti ? 'Skryť podrobnosti' : 'Podrobnosti'}
        </button>
        {#if podrobnosti}<pre class="vyber-text">{p.podrobnosti}</pre>{/if}
      {/if}
    {:else if p.stav === 'hotovo' && rozb && !vBaliku}
      <div class="archiv {rozb.stav}">
        <Ikona meno={rozb.stav === 'heslo' ? 'zamok' : 'balik'} velkost={15} />
        {#if rozb.stav === 'bezi'}
          <span>Rozbaľujem{rozb.podiel != null ? ` (${Math.floor(rozb.podiel * 100)} %)` : '…'}</span>
          <div class="priebeh-archivu"><Kometa hodnota={rozb.podiel ?? null} stav="bezi" popis="Priebeh rozbaľovania" /></div>
        {:else if rozb.stav === 'hotovo'}
          <span>{rozb.text}{rozb.ciel ? ` → ${rozb.ciel}` : ''}</span>
        {:else if rozb.stav === 'vypnute'}
          <span>Archív</span>
          <button class="tl male-tl" onclick={() => skus('rozbalit', p.id)}>Rozbaliť</button>
        {:else if rozb.stav === 'heslo'}
          <span>{rozb.text}</span>
          <form
            class="heslo"
            onsubmit={(e) => {
              e.preventDefault()
              zadatHeslo()
            }}
          >
            <input class="pole" type="password" bind:value={noveHeslo} placeholder="Heslo k archívu" aria-label="Heslo k archívu" />
            <button class="tl hlavne" disabled={!noveHeslo}>Rozbaliť</button>
          </form>
        {:else if rozb.stav === 'chyba'}
          <span class="chyba">{rozb.text}</span>
          <button class="tl male-tl" onclick={() => skus('rozbalit', p.id)}>Skúsiť znova</button>
        {:else}
          <span>{rozb.text}</span>
        {/if}
      </div>
    {:else if p.stav === 'hotovo' && p.titulky_chybaju}
      <div class="titulky-chybaju male">
        {#if p.krok}
          <span class="tlmene">{p.krok}…</span>
        {:else}
          <span>Chýbajú titulky: {p.titulky_chybaju}</span>
          <button class="tl male-tl" onclick={() => skus('titulky_doplnit', [p.id])}>Doplniť titulky</button>
          {#if p.titulky_dovod}
            <span class="dovod tlmene">Prečo: {dovodTitulkov(p)}</span>
          {/if}
        {/if}
      </div>
    {:else if p.stav === 'rozbalene'}
      <p class="male tlmene">Na stránke bolo viac videí – každé je vo fronte samostatne.</p>
    {/if}
    {#if p.stav === 'hotovo' && p.dabing}
      <p class="male tlmene">
        Video je v rade titulkov z dabingu (karta Titulky a preklad) – kým je tam, Kometa ho nezmaže.
      </p>
    {/if}
    {#if p.stav === 'hotovo' && pr}
      <div class="preklad male {pr.stav}" role="status" aria-label="Preklad titulkov IRIS">
        <Ikona meno="jazyky" velkost={15} />
        {#if pr.stav === 'caka'}
          <span
            >{pr.vymena
              ? `Čaká na výmenu prekladu titulkov (${kodyPrekladu}) – video ostáva na mieste`
              : `Čaká na preklad titulkov IRIS (${kodyPrekladu}) – video je v „2 Prekladá sa“`}</span
          >
        {:else if pr.stav === 'bezi'}
          <span>{pr.text || 'Prekladám titulky IRIS…'}</span>
          <div class="priebeh-prekladu"><Kometa hodnota={pr.podiel ?? null} stav="bezi" popis="Priebeh prekladu titulkov" /></div>
        {:else if pr.stav === 'hotovo'}
          <span
            >{pr.vymena ? pr.dovod : `Titulky IRIS ${kodyPrekladu} sú vložené – video je v „3 Preložené“`}</span
          >
        {:else if pr.stav === 'chyba'}
          <span class="chyba">Preklad sa nepodaril: {pr.dovod}</span>
          <button class="tl male-tl" onclick={() => skus('preklad_uloha_znova', p.id)}>Skúsiť preklad znova</button>
        {:else if pr.stav === 'zastavene'}
          <span class="tlmene">Preklad zastavený: {pr.dovod}</span>
        {/if}
        {#if chraneny}
          {#if potvrditZrusenie}
            <span class="potvrdenie" role="alertdialog" aria-label="Zrušiť preklad">
              <span
                >{pr.vymena
                  ? 'Zrušiť výmenu prekladu? Nič ďalšie sa nezmení.'
                  : 'Zrušiť preklad? Video a titulky ostanú v „2 Prekladá sa“, zruší sa len úloha.'}</span
              >
              <button class="tl male-tl nebezpecne" onclick={zrusitPreklad}>Áno, zrušiť preklad</button>
              <button class="tl male-tl tiche" onclick={() => (potvrditZrusenie = false)}>Nie</button>
            </span>
          {:else}
            <button class="tl male-tl" onclick={() => (potvrditZrusenie = true)}>Zrušiť preklad</button>
          {/if}
        {/if}
      </div>
    {/if}
  </div>

  <div class="vpravo">
    {#if p.stav === 'stahuje'}
      <strong class="cisla">{rychlostText(p.rychlost)}</strong>
      <span class="male tlmene cisla"
        >{p.zostava ? `ešte ${zostava(p.zostava)}` : p.podiel != null ? `${Math.floor(p.podiel * 100)} %` : 'pripravujem…'}</span
      >
    {:else if p.stav === 'pauza'}
      <span class="stav pauza">Pozastavené</span>
    {:else if p.stav === 'caka' && prestavka}
      <span class="stav" title="Šetrné sťahovanie: prestávka medzi videami">Prestávka</span>
      <span class="male tlmene cisla">ešte {Math.ceil(prestavka)} s</span>
    {:else if p.stav === 'caka'}
      <span class="stav">Čaká</span>
    {:else if p.stav === 'hotovo' && pr?.stav === 'bezi'}
      <span class="stav">Prekladá sa</span>
    {:else if p.stav === 'hotovo' && chraneny}
      <span class="stav" title="Hromadné mazanie a čistenie frontu túto položku nezoberú">{pr?.stav === 'chyba' ? 'Preklad zlyhal' : 'Čaká na preklad'}</span>
    {:else if p.stav === 'hotovo'}
      <span class="stav ok"><Ikona meno="fajka" velkost={16} /> Hotovo</span>
    {:else if p.stav === 'chyba'}
      <span class="stav err">Nepodarilo sa</span>
    {/if}
  </div>

  <div class="akcie">
    {#if mozeHeslo}
      <button
        class="tl ikona"
        class:zapnute={p.s_heslom}
        title={p.s_heslom ? 'Zmeniť heslo' : 'Zadať heslo vopred'}
        aria-label={p.s_heslom ? 'Zmeniť heslo' : 'Zadať heslo vopred'}
        aria-expanded={vopred}
        onclick={() => (vopred = !vopred)}
      >
        <Ikona meno="zamok" />
      </button>
    {/if}
    {#if p.stav === 'stahuje' || p.stav === 'caka'}
      <button class="tl ikona" title="Pozastaviť" aria-label="Pozastaviť" onclick={() => skus('pozastavit', [p.id])}>
        <Ikona meno="pauza" />
      </button>
    {:else if p.stav === 'pauza'}
      <button class="tl ikona" title="Pokračovať" aria-label="Pokračovať" onclick={() => skus('spustit', [p.id])}>
        <Ikona meno="play" />
      </button>
    {:else if p.stav === 'chyba'}
      <button class="tl ikona" title="Skúsiť znova" aria-label="Skúsiť znova" onclick={() => skus('spustit', [p.id])}>
        <Ikona meno="znova" />
      </button>
    {:else if p.stav === 'hotovo'}
      <button class="tl ikona" title="Otvoriť priečinok" aria-label="Otvoriť priečinok" onclick={() => skus('otvorit', p.id)}>
        <Ikona meno="priecinok" />
      </button>
    {/if}
    <button class="tl ikona" title="Kopírovať odkaz" aria-label="Kopírovať odkaz" onclick={kopirovat}>
      <Ikona meno="kopirovat" />
    </button>
    {#if chraneny}
      <!-- čaká na preklad: odstrániť sa dá len cez „Zrušiť preklad“ -->
    {:else if p.stav === 'hotovo'}
      <Menu
        popis="Odstrániť"
        ikona="kos"
        trieda="tl ikona nebezpecne"
        polozky={[
          { text: 'Odstrániť zo zoznamu (súbor ostane)', ikona: 'zavriet', akcia: () => skus('odstranit', [p.id]) },
          {
            text: 'Odstrániť aj súbor…',
            ikona: 'kos',
            nebezpecne: true,
            akcia: () => (app.dialog = { druh: 'zmazat', co: 'subory', ids: [p.id] }),
          },
        ]}
      />
    {:else}
      <button
        class="tl ikona nebezpecne"
        title="Zrušiť a odstrániť"
        aria-label="Zrušiť a odstrániť"
        onclick={() => skus('odstranit', [p.id])}
      >
        <Ikona meno="kos" />
      </button>
    {/if}
  </div>
</article>

<style>
  .heslo {
    display: flex;
    gap: var(--s2);
    margin-top: var(--s2);
    max-width: 420px;
  }
  .heslo .pole {
    height: 34px;
  }
  .archiv {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2);
    margin-top: var(--s2);
    color: var(--ink-2);
    font-size: var(--t-s);
  }
  .archiv.hotovo {
    color: var(--ok);
  }
  .archiv .heslo {
    margin-top: 0;
    flex-basis: 100%;
  }
  .priebeh-archivu {
    flex: 1;
    min-width: 160px;
  }
  .male-tl {
    height: 28px;
    padding: 0 var(--s3);
  }
  .preklad {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2);
    margin-top: var(--s2);
    color: var(--ink-2);
  }
  .preklad.hotovo {
    color: var(--ok);
  }
  .preklad .potvrdenie {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2);
  }
  .priebeh-prekladu {
    flex: 1;
    min-width: 160px;
  }
  .setrne,
  .fronta-yt {
    color: var(--accent-ink);
    font-weight: 600;
  }
  .titulky-chybaju {
    display: flex;
    align-items: center;
    gap: var(--s2);
    flex-wrap: wrap;
    margin-top: var(--s1);
  }
  .titulky-chybaju .dovod {
    flex-basis: 100%;
  }
  .s-heslom {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--accent);
    font-weight: 600;
  }
  .zapnute {
    color: var(--accent);
  }
  .volba {
    width: 18px;
    height: 18px;
    accent-color: var(--accent);
    cursor: pointer;
  }
  .polozka.vybrana {
    background: var(--accent-soft);
  }
  .polozka:has(.volba) {
    grid-template-columns: auto auto minmax(0, 1fr) auto auto;
  }
  .polozka {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr) auto auto;
    align-items: center;
    gap: var(--s4);
    padding: var(--s3) var(--s3) var(--s3) var(--s3);
    border-radius: var(--r-panel);
    transition: background-color 0.15s;
  }
  .polozka:hover,
  .polozka:focus-within {
    background: var(--panel);
  }
  .nahlad {
    position: relative;
    display: grid;
    place-items: center;
    width: 128px;
    aspect-ratio: 16 / 9;
    overflow: hidden;
    border-radius: 10px;
    background: linear-gradient(135deg, var(--accent-soft), var(--sunken) 75%);
    color: var(--accent-ink);
  }
  .nahlad.hotovo {
    width: 72px;
    border-radius: 8px;
  }
  .nahlad img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .dlzka {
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
  .hlavne {
    min-width: 0;
    display: flex;
    flex-direction: column;
    gap: 5px;
  }
  h3 {
    font-family: var(--font-text);
    font-size: var(--t-m);
    font-weight: 650;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .hotovo h3 {
    font-weight: 600;
  }
  .meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 2px var(--s3);
    min-width: 0;
    overflow: hidden;
    font-size: var(--t-s);
    color: var(--muted);
  }
  .meta > span {
    white-space: nowrap;
  }
  .subor,
  .autor {
    overflow: hidden;
    text-overflow: ellipsis;
    min-width: 0;
  }
  .priebeh {
    padding: 6px 8px 2px 0;
  }
  .chyba {
    color: var(--err);
    font-size: var(--t-s);
    font-weight: 600;
  }
  .viac {
    align-self: flex-start;
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent-ink);
    font: 600 var(--t-xs) / 1.4 var(--font-text);
    cursor: pointer;
  }
  pre {
    margin: 0;
    padding: var(--s2) var(--s3);
    border-radius: var(--r-ctl);
    background: var(--sunken);
    color: var(--ink-2);
    font: 400 var(--t-xs) / 1.5 var(--font-text);
    white-space: pre-wrap;
    word-break: break-word;
    max-height: 160px;
    overflow: auto;
  }
  .vpravo {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 2px;
    min-width: 92px;
    text-align: right;
  }
  .vpravo strong {
    font: 650 var(--t-l) / 1.1 var(--font-display);
    font-variation-settings: 'opsz' 24;
  }
  .stav {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    font-size: var(--t-s);
    font-weight: 600;
    color: var(--muted);
  }
  .stav.pauza {
    color: var(--warn);
  }
  .stav.ok {
    color: var(--ok);
  }
  .stav.err {
    color: var(--err);
  }
  .akcie {
    display: flex;
    gap: 2px;
    opacity: 0.55;
    transition: opacity 0.15s;
  }
  .polozka:hover .akcie,
  .polozka:focus-within .akcie {
    opacity: 1;
  }
  @media (max-width: 860px) {
    .polozka {
      grid-template-columns: auto minmax(0, 1fr) auto;
    }
    .vpravo {
      display: none;
    }
    .nahlad {
      width: 88px;
    }
  }
</style>
