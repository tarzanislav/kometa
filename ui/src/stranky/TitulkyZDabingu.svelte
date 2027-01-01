<script lang="ts">
  // Titulky z dabingu (karta Titulky a preklad): vlastné videá, priečinok alebo celý kanál, jazyk
  // a zvuková stopa, odhad času a miesta, čo sa preskočí a prečo; rad s pauzou, zrušením a opakovaním.
  import { app, skus, toast } from '../lib/app.svelte'
  import { dlzka, pocet, velkost, zostava } from '../lib/format'
  import type { UlohaDabingu, VideoDabingu } from '../lib/typy'
  import Ikona from '../components/Ikona.svelte'
  import Kometa from '../components/Kometa.svelte'
  import Prepinac from '../components/Prepinac.svelte'

  type Jazyk = 'cs' | 'sk'
  /** Koľko riadkov ukázať (kanál môže mať tisíce videí). */
  const KROK = 100
  /** Dočasný zvuk na hodinu videa. */
  const ZVUK_NA_HODINU = 115_200_000
  const JAZYKY: [Jazyk, string][] = [
    ['cs', 'Čeština'],
    ['sk', 'Slovenčina'],
  ]
  const STAVY: Record<UlohaDabingu['stav'], string> = {
    caka: 'Čaká',
    bezi: 'Pracujem',
    hotovo: 'Hotovo – titulky sú vo videu',
    vedla: 'Hotovo – titulky sú vedľa videa',
    chyba: 'Nepodarilo sa',
    zrusene: 'Zrušené',
  }

  let videa = $state<VideoDabingu[]>([])
  /** stopa pre jazyk („cs:cesta“ → číslo stopy, 0 = nevytvárať) */
  let volby = $state<Record<string, number>>({})
  let cesta = $state('')
  let nacitava = $state(false)
  let pridava = $state(false)
  let nahradit = $state(false)
  let volne = $state<number | null>(null)
  let ukazane = $state(KROK)
  let ukazanePreskocene = $state(KROK)
  let potvrdit = $state('')

  const rad = $derived(app.stav?.dabing)
  const ulohy = $derived(rad?.ulohy ?? [])
  const skoncene = $derived(ulohy.some((u) => ['hotovo', 'vedla', 'zrusene'].includes(u.stav)))
  const jazyky = $derived(app.stav?.rec?.jazyky ?? [])
  const jazyk = (j: string) => jazyky.find((x) => x.kod === j)
  const rezim = $derived(app.nastavenia?.rec_rezim ?? 'presny')

  const pouzitelne = $derived(videa.filter((v) => !v.preskocit))
  const preskocene = $derived(videa.filter((v) => v.preskocit))
  const suDabingy = $derived(pouzitelne.some((v) => v.ma_dabing.length))

  const kluc = (v: VideoDabingu, j: Jazyk) => `${j}:${v.cesta}`
  /** Stopy, ktoré môžu byť v jazyku: označené ním alebo bez údaja. */
  const stopy = (v: VideoDabingu, j: Jazyk) => v.stopy.filter((s) => !s.jazyk || s.jazyk === j)
  const nahradi = (v: VideoDabingu, j: Jazyk) => v.ma_dabing.includes(j)
  const mozne = (v: VideoDabingu, j: Jazyk) => !!jazyk(j)?.pripraveny && (!nahradi(v, j) || nahradit)
  const zvolena = (v: VideoDabingu, j: Jazyk) => (mozne(v, j) ? (volby[kluc(v, j)] ?? 0) : 0)

  const praca = $derived(
    pouzitelne.flatMap((v) =>
      JAZYKY.filter(([j]) => zvolena(v, j) > 0).map(([j]) => ({ video: v, jazyk: j, stopa: zvolena(v, j) })),
    ),
  )
  const videiVPraci = $derived(new Set(praca.map((p) => p.video.cesta)).size)
  const sekund = $derived(
    praca.reduce(
      (s, p) => s + (p.video.trvanie_ms / 60_000) * (rad?.rychlost.find((r) => r.jazyk === p.jazyk)?.sekund_na_minutu ?? 0),
      0,
    ),
  )
  const zmerana = $derived(praca.every((p) => rad?.rychlost.find((r) => r.jazyk === p.jazyk)?.zmerana))
  /** Naraz je na disku zvuk jedného videa a jeho nová kópia. */
  const miesto = $derived(
    Math.max(0, ...praca.map((p) => p.video.velkost)) +
      Math.max(0, ...praca.map((p) => (p.video.trvanie_ms / 3_600_000) * ZVUK_NA_HODINU)),
  )
  const maloMiesta = $derived(volne != null && praca.length > 0 && miesto > volne)
  const nevybrane = $derived(
    pouzitelne.filter((v) => !v.ponuka.length && JAZYKY.every(([j]) => !volby[kluc(v, j)])).length,
  )

  async function nacitat(cesty: string[]) {
    if (!cesty.length) return
    nacitava = true
    const r = await skus<{ videa: VideoDabingu[]; volne: number | null; najviac: boolean }>('dabing_nacitaj', cesty)
    nacitava = false
    if (!r) return
    for (const v of r.videa) for (const [j, s] of v.ponuka) volby[kluc(v, j)] ??= s
    videa = [...videa.filter((v) => !r.videa.some((x) => x.cesta === v.cesta)), ...r.videa]
    volne = r.volne
    if (!r.videa.length) toast('Nenašli sa žiadne videá.', 'chyba')
    else if (r.najviac) toast('Priečinok má veľmi veľa súborov – načítala sa len časť. Zvyšok pridaj po priečinkoch.', 'info')
  }

  async function vybrat(priecinky: boolean) {
    const r = await skus<string[]>('dabing_vybrat', priecinky)
    if (r?.length) await nacitat(r)
  }

  function nacitatCestu(e: SubmitEvent) {
    e.preventDefault()
    const c = cesta.trim()
    if (!c) return
    cesta = ''
    nacitat([c])
  }

  async function vytvorit() {
    pridava = true
    const r = await skus<{ pridane: number; chyby: string[] }>(
      'dabing_pridat',
      praca.map((p) => ({
        cesta: p.video.cesta,
        jazyk: p.jazyk,
        stopa: p.stopa,
        trvanie_ms: p.video.trvanie_ms,
        nahradit: nahradi(p.video, p.jazyk),
      })),
    )
    pridava = false
    if (!r) return
    if (r.pridane) {
      toast(`V rade: ${pocet(r.pridane, 'titulky', 'titulky', 'titulkov')}. Videá ostanú na mieste.`, 'ok')
      const hotove = new Set(praca.map((p) => p.video.cesta))
      videa = videa.filter((v) => !hotove.has(v.cesta))
      nahradit = false
    }
    if (r.chyby.length) toast(`Nevytvoria sa: ${r.chyby.join('; ')}`, 'chyba')
  }

  async function zrusit(u: UlohaDabingu) {
    potvrdit = ''
    if (await skus<boolean>('dabing_zrusit', u.id)) toast('Zrušené. Video ostalo, ako bolo.', 'ok')
  }

  async function vratit(id: string, kde: string) {
    if (await skus<boolean>('dabing_vratit', id, kde)) {
      toast('Predošlé titulky z dabingu sú späť.', 'ok')
      if (videa.some((v) => v.cesta === kde)) await nacitat([kde])
    }
  }

  const skratka = (j: string) => (j === 'cs' ? 'CZ' : 'SK')
</script>

{#if ulohy.length}
  <section class="plocha krok" aria-labelledby="h-rad-dabing">
    <div class="hlava">
      <h2 id="h-rad-dabing">Rad titulkov z dabingu</h2>
      <span class="tlacidla">
        {#if rad?.pauza}
          <button class="tl" onclick={() => skus('dabing_pokracovat')}><Ikona meno="play" velkost={16} /> Pokračovať</button>
        {:else if rad?.caka}
          <button class="tl" onclick={() => skus('dabing_pozastavit')}><Ikona meno="pauza" velkost={16} /> Pozastaviť</button>
        {/if}
        {#if skoncene}
          <button class="tl tiche" onclick={() => skus('dabing_vycistit')}>
            <Ikona meno="vycistit" velkost={16} /> Vyčistiť skončené
          </button>
        {/if}
      </span>
    </div>
    {#if rad?.pauza}<p class="male" role="status">Rad je pozastavený. Hotová práca ostala a bude sa pokračovať tam, kde skončila.</p>{/if}
    <ul class="ulohy" aria-live="polite">
      {#each ulohy as u (u.id)}
        <li class={u.stav}>
          <div class="uloha-hlava">
            <strong class="vyber-text" title={u.cesta}>{u.nazov}</strong>
            <span class="male tlmene">{skratka(u.jazyk)}</span>
            <span class="male stav">{STAVY[u.stav]}</span>
            {#if u.vysledok && ['hotovo', 'vedla'].includes(u.stav)}
              <button class="tl ikona" title="Ukázať v priečinku" aria-label="Ukázať {u.nazov} v priečinku"
                onclick={() => skus('otvorit_subor', u.vysledok)}><Ikona meno="priecinok" velkost={16} /></button>
            {/if}
            {#if u.vratit}
              <button class="tl male-tl" onclick={() => vratit(u.id, u.cesta)}>Vrátiť predošlé titulky</button>
            {/if}
            {#if u.stav === 'chyba'}
              <button class="tl male-tl" onclick={() => skus('dabing_znova', u.id)}>Skúsiť znova</button>
            {/if}
            {#if ['caka', 'bezi', 'chyba'].includes(u.stav)}
              {#if potvrdit === u.id}
                <span class="tlacidla" role="alertdialog" aria-label="Zrušiť titulky {u.nazov}">
                  <span class="male">Video ostane, ako je.</span>
                  <button class="tl male-tl nebezpecne" onclick={() => zrusit(u)}>Áno, zrušiť</button>
                  <button class="tl male-tl tiche" onclick={() => (potvrdit = '')}>Nie</button>
                </span>
              {:else}
                <button class="tl male-tl" onclick={() => (potvrdit = u.id)}>Zrušiť</button>
              {/if}
            {/if}
          </div>
          {#if u.stav === 'bezi'}<Kometa hodnota={u.podiel ?? null} stav="bezi" popis="Priebeh prepisu" />{/if}
          {#if u.text || u.dovod}
            <span class="male tlmene" class:chyba-text={u.stav === 'chyba'}>{u.dovod || u.text}</span>
          {/if}
          {#each u.upozornenia as x (x)}<span class="male tlmene">{x}</span>{/each}
          {#if u.neiste.length && ['hotovo', 'vedla'].includes(u.stav)}
            <details class="male">
              <summary>Skontroluj si {pocet(u.neiste.length, 'miesto', 'miesta', 'miest')}, kde si Kometa nebola istá</summary>
              <p class="tlmene cisla vyber-text">{u.neiste.join(', ')}</p>
            </details>
          {/if}
        </li>
      {/each}
    </ul>
    <p class="male tlmene">
      Ide to po jednom videu a nie naraz s prekladom titulkov. Kometu môžeš zavrieť – po spustení pokračuje.
    </p>
  </section>
{/if}

<section class="plocha krok" aria-labelledby="h-dabing">
  <h2 id="h-dabing"><span class="cislo">1</span> Vyber videá s českým alebo slovenským dabingom</h2>
  <p class="male tlmene">
    Kometa si vypočuje dabing a napíše, čo v ňom zaznie. Sú to <b>titulky podľa dabingu, nie preklad</b> – dabing býva
    skrátený alebo voľnejší než originál. Všetko sa deje v tvojom počítači: zvuk ani text nikam neodchádza.
  </p>
  {#each jazyky as j (j.kod)}
    {#if j.prekazka}
      <div class="upozornenie" role="status">
        <Ikona meno="pozor" velkost={18} />
        <span>{#if !j.prekazka.startsWith(j.nazov)}<b>{j.nazov}:</b>{' '}{/if}{j.prekazka}</span>
        {#if app.stav?.rec?.procesor !== false && j.chyba.some((id) => app.stav?.rec?.modely.find((m) => m.id === id)?.zverejneny)}
          <button class="tl" onclick={() => (app.stranka = 'nastavenia')}>Nastavenia → Titulky z dabingu</button>
        {/if}
      </div>
    {/if}
  {/each}
  <div class="vyber-suborov">
    <button class="tl" onclick={() => vybrat(false)} disabled={nacitava}>
      <Ikona meno="subor" velkost={16} /> Pridať videá…
    </button>
    <button class="tl" onclick={() => vybrat(true)} disabled={nacitava}>
      <Ikona meno="priecinok" velkost={16} /> Pridať priečinok alebo celý kanál…
    </button>
  </div>
  <form class="cesta" onsubmit={nacitatCestu}>
    <label class="skryte" for="dabing-cesta">Cesta k videu alebo priečinku</label>
    <input id="dabing-cesta" class="pole" bind:value={cesta} placeholder="alebo vlož cestu k videu či priečinku"
      autocomplete="off" spellcheck="false" />
    <button class="tl" type="submit" disabled={nacitava || !cesta.trim()}>Načítať</button>
  </form>
  {#if nacitava}
    <p class="male tlmene" role="status">
      Pozerám, čo je vo videách…{rad?.hladanie ? ` ${rad.hladanie[0]} z ${rad.hladanie[1]}` : ''}
    </p>
  {/if}

  {#if videa.length}
    <div class="hlava">
      <span class="male tlmene">
        {pocet(pouzitelne.length, 'video', 'videá', 'videí')}{preskocene.length ? `, preskočí sa ${preskocene.length}` : ''}
      </span>
      <button class="tl tiche" onclick={() => ((videa = []), (volby = {}))}>
        <Ikona meno="vycistit" velkost={16} /> Vyčistiť zoznam
      </button>
    </div>
    {#if nevybrane}
      <p class="male pozor">
        Pri {pocet(nevybrane, 'videu', 'videách', 'videách')} nie je isté, v ktorej zvukovej stope je čeština alebo slovenčina.
        Kometa nebude hádať – vyber stopu v zozname.
      </p>
    {/if}
    {#if suDabingy}
      <Prepinac
        nazov="Vytvoriť znova aj tam, kde už titulky z dabingu sú"
        bind:zapnute={nahradit}
        popis="Nahradia sa len titulky z dabingu v tom istom jazyku. Predošlé sa odložia a dajú sa vrátiť; ostatné titulky sa nemenia."
      />
    {/if}
    {#if pouzitelne.length}
      <ul class="subory" aria-label="Videá na titulky z dabingu">
        {#each pouzitelne.slice(0, ukazane) as v (v.cesta)}
          <li>
            <div class="nazov">
              <strong class="vyber-text" title={v.cesta}>{v.nazov}</strong>
              <span class="male tlmene cisla">{dlzka(v.trvanie_ms / 1000)}</span>
              {#if v.priecinok}<span class="male tlmene">{v.priecinok}</span>{/if}
              {#each v.vratit as [j, id] (id)}
                <button class="tl male-tl" onclick={() => vratit(id, v.cesta)}>Vrátiť predošlé titulky ({skratka(j)})</button>
              {/each}
            </div>
            <div class="stopy male">
              {#each JAZYKY as [j, nazov] (j)}
                {#if stopy(v, j).length}
                  <label>
                    {nazov}
                    <select class="vyber maly" disabled={!mozne(v, j)} value={zvolena(v, j)}
                      onchange={(e) => (volby[kluc(v, j)] = +e.currentTarget.value)} aria-label="{nazov} – {v.nazov}">
                      <option value={0}>{nahradi(v, j) && !nahradit ? 'titulky z dabingu už má' : 'nevytvárať'}</option>
                      {#each stopy(v, j) as s (s.cislo)}<option value={s.cislo}>{s.popis}</option>{/each}
                    </select>
                  </label>
                {/if}
              {/each}
            </div>
            {#if v.ma_autora.length}
              <span class="male tlmene">
                Už má titulky {v.ma_autora.map(skratka).join(', ')} – ostanú a budú mať prednosť.
              </span>
            {/if}
            {#if v.vedla}
              <span class="male tlmene">Do tohto súboru sa titulky nedajú vložiť – uložia sa vedľa neho (.srt).</span>
            {/if}
          </li>
        {/each}
      </ul>
      {#if pouzitelne.length > ukazane}
        <button class="tl tiche" onclick={() => (ukazane += 5 * KROK)}>Ukázať ďalšie (ešte {pouzitelne.length - ukazane})</button>
      {/if}
    {/if}
    {#if preskocene.length}
      <details open={!pouzitelne.length}>
        <summary><b>Preskočí sa ({preskocene.length})</b></summary>
        <ul class="subory">
          {#each preskocene.slice(0, ukazanePreskocene) as v (v.cesta)}
            <li><span class="vyber-text" title={v.cesta}>{v.nazov}</span><span class="male tlmene">{v.preskocit}</span></li>
          {/each}
        </ul>
        {#if preskocene.length > ukazanePreskocene}
          <button class="tl tiche" onclick={() => (ukazanePreskocene += 5 * KROK)}>
            Ukázať ďalšie (ešte {preskocene.length - ukazanePreskocene})
          </button>
        {/if}
      </details>
    {/if}
  {/if}
</section>

<section class="plocha krok" aria-labelledby="h-vytvorit">
  <h2 id="h-vytvorit"><span class="cislo">2</span> Vytvoriť titulky</h2>
  {#if praca.length}
    <p role="status" class="odhad">
      Potrvá to asi <b>{zostava(sekund)}</b>
      <span class="male tlmene">
        ({rezim === 'rychly' ? 'rýchly' : 'presný'} režim, {zmerana ? 'podľa rýchlosti tohto počítača' : 'hrubý odhad – spresní sa po prvom videu'}).
        Treba asi {velkost(miesto)} voľného miesta; po skončení sa uvoľní.
      </span>
    </p>
    {#if maloMiesta}
      <p class="male pozor" role="alert">Na disku je voľných len {velkost(volne)}. Najprv uvoľni miesto.</p>
    {/if}
  {/if}
  <div class="pata">
    <span class="male tlmene">
      Titulky sa vložia do videa ako ďalšia stopa „Čeština – podľa dabingu“ alebo „Slovenčina – podľa dabingu“. Obraz, zvuk
      a ostatné titulky sa nezmenia. Automatický prepis nie je bez chýb, najmä pri menách, hluku a hudbe – miesta, kde si
      Kometa nebola istá, potom vypíše.
    </span>
    <button class="tl hlavne" disabled={!praca.length || pridava || nacitava} onclick={vytvorit}>
      <Ikona meno="titulky" velkost={16} />
      Vytvoriť titulky{videiVPraci ? ` (${pocet(videiVPraci, 'video', 'videá', 'videí')})` : ''}
    </button>
  </div>
</section>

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
  .cislo {
    display: inline-grid;
    place-items: center;
    flex: none;
    width: 26px;
    height: 26px;
    border-radius: 50%;
    background: var(--accent);
    color: var(--on-accent);
    font-size: var(--t-s);
  }
  .upozornenie {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2) var(--s3);
    padding: var(--s3) var(--s4);
    border-radius: var(--r-ctl);
    background: var(--warn-soft);
  }
  .upozornenie > span {
    flex: 1;
    min-width: 200px;
  }
  .vyber-suborov,
  .cesta,
  .tlacidla {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2) var(--s3);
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
  .pata > span {
    flex: 1;
    min-width: 240px;
    max-width: 75ch;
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
  .subory > li,
  .ulohy > li {
    display: grid;
    gap: var(--s1);
    min-width: 0;
    padding: var(--s2) var(--s3);
    border-radius: var(--r-ctl);
  }
  .subory > li:hover {
    background: var(--sunken);
  }
  .nazov,
  .stopy {
    display: flex;
    flex-wrap: wrap;
    align-items: baseline;
    gap: var(--s1) var(--s3);
  }
  .stopy label {
    display: inline-flex;
    align-items: center;
    gap: var(--s1);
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
  .ulohy li.hotovo .stav,
  .ulohy li.vedla .stav {
    color: var(--ok);
  }
  .ulohy li.chyba .stav,
  .chyba-text {
    color: var(--err);
  }
  .pozor {
    color: var(--warn);
  }
  summary {
    cursor: pointer;
  }
  .male-tl {
    height: 28px;
    padding: 0 var(--s3);
  }
</style>
