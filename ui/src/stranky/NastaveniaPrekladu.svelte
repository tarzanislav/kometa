<script lang="ts">
  // Nastavenia → Preklad titulkov: offline preklad modelmi IRIS, stav modelov (stiahnuť / odstrániť),
  // presný alebo rýchly preklad, priečinok prekladov a počet vlákien.
  import { app, nastav, skus, toast } from '../lib/app.svelte'
  import { velkost } from '../lib/format'
  import type { JazykPrekladu, ModelPrekladu } from '../lib/typy'
  import Ikona from '../components/Ikona.svelte'
  import Prepinac from '../components/Prepinac.svelte'
  import Segment from '../components/Segment.svelte'

  const n = $derived(app.nastavenia!)
  const p = $derived(app.stav?.preklad)
  const info = $derived(app.init?.preklad)
  let rezim = $state<'presny' | 'rychly'>(app.nastavenia?.preklad_rezim ?? 'presny')
  $effect(() => {
    rezim = app.nastavenia?.preklad_rezim ?? 'presny'
  })

  const modelPara = (par: string): ModelPrekladu | undefined => p?.modely.find((m) => m.par === par)
  const nazvy = (pary: string[]) => pary.map((x) => modelPara(x)?.nazov ?? x.toUpperCase()).join(' + ')

  /** Priebeh sťahovania modelov jazyka (0–1) a text pod ním. */
  function priebeh(j: JazykPrekladu): { podiel: number; text: string } {
    const modely = j.modely.map(modelPara).filter((m): m is ModelPrekladu => !!m && (m.stahuje || m.caka))
    const spolu = modely.reduce((s, m) => s + m.velkost, 0) || 1
    const hotovo = modely.reduce((s, m) => s + (m.stahuje ? m.stiahnute : m.rozpracovane), 0)
    const bezi = modely.find((m) => m.stahuje)
    const text = !bezi
      ? 'Čaká na stiahnutie…'
      : bezi.overuje
        ? `Overujem ${bezi.nazov} (SHA-256)…`
        : `Sťahujem ${bezi.nazov} – ${velkost(bezi.stiahnute)} z ${velkost(bezi.velkost)}`
    return { podiel: Math.min(1, hotovo / spolu), text }
  }

  function stavJazyka(j: JazykPrekladu): string {
    if (j.pripraveny) {
      const zoznam = j.modely
        .map((x) => {
          const m = modelPara(x)
          return `${m?.nazov ?? x.toUpperCase()}${m?.z_iris ? ' (z aplikácie IRIS)' : ''}`
        })
        .join(' + ')
      return `${j.modely.length > 1 ? 'Modely' : 'Model'} ${zoznam}`
    }
    if (p?.zistuje && j.chyba.some((x) => modelPara(x)?.overuje)) return 'Zisťujem, či sú modely nainštalované…'
    return `Chýba ${nazvy(j.chyba)} (${velkost(j.velkost_chyba)})`
  }

  async function stiahnut(j: JazykPrekladu) {
    const r = await skus<{ pridane: string[]; vety: string[] }>('preklad_stiahnut', [`jazyk:${j.kod}`])
    // pri prvom stiahnutí krátka veta s licenciou modelu
    if (r?.vety.length) toast(r.vety.join(' '), 'info')
  }

  async function odstranit(m: ModelPrekladu) {
    await skus('preklad_odstranit', m.par)
  }

  async function zmenitPriecinok() {
    const c = await skus<string>('preklad_priecinok_vybrat')
    if (c && app.nastavenia) app.nastavenia.preklad_priecinok = c
  }

  /** „1 jadro“, „2 jadrá“, „8 jadier“ */
  const jadier = (k: number) => `${k} ${k === 1 ? 'jadro' : k >= 2 && k <= 4 ? 'jadrá' : 'jadier'}`
  const jadra = $derived(info?.jadra ?? 1)
  const predvoleneVlakna = $derived(info?.vlakna_predvolene ?? 1)
</script>

<section class="plocha blok" aria-labelledby="h-preklad">
  <h2 id="h-preklad">Preklad titulkov</h2>
  <div class="riadky">
    <Prepinac
      nazov="Offline preklad titulkov (IRIS)"
      zapnute={n.preklad_zapnute ?? true}
      popis="Keď video nemá titulky v tvojom jazyku, Kometa ich preloží z ruštiny sama, bez internetu – modelmi z prekladača IRIS. Modely sa stiahnu raz (každý asi 200 – 235 MB)."
      zmena={(v) => nastav({ preklad_zapnute: v })}
    />
    <div class="riadok">
      <div>
        <p class="nazov">Spôsob prekladu</p>
        <p class="male tlmene">
          Presný preklad hľadá najlepšiu vetu (hľadanie lúčom). Rýchly je niekoľkokrát rýchlejší a trochu menej
          presný – hodí sa pre veľké kanály.
        </p>
      </div>
      <Segment
        popis="Spôsob prekladu"
        bind:hodnota={rezim}
        zmena={(v) => nastav({ preklad_rezim: v })}
        moznosti={[
          { id: 'presny', text: 'Presný preklad' },
          { id: 'rychly', text: 'Rýchly preklad' },
        ]}
      />
    </div>

    <div class="jazyky" role="list" aria-label="Modely pre jazyky titulkov">
      {#each p?.jazyky ?? [] as j (j.kod)}
        <div class="jazyk" role="listitem">
          <div class="popis">
            <p class="nazov">{j.nazov}{#if j.zapnuty}<span class="znacka">zapnuté v titulkoch</span>{/if}</p>
            {#if j.stahuje}
              {@const pr = priebeh(j)}
              <div
                class="lista"
                role="progressbar"
                aria-label="Sťahovanie modelov – {j.nazov}"
                aria-valuemin="0"
                aria-valuemax="100"
                aria-valuenow={Math.round(pr.podiel * 100)}
              >
                <span style:width="{Math.round(pr.podiel * 100)}%"></span>
              </div>
              <p class="male tlmene">{pr.text}</p>
            {:else}
              <p class="male" class:tlmene={!j.pripraveny}>{stavJazyka(j)}</p>
            {/if}
          </div>
          {#if j.stahuje}
            <button class="tl tiche" onclick={() => skus('preklad_zrusit')}>Zrušiť</button>
          {:else if j.pripraveny}
            <span class="stav-ok"><Ikona meno="fajka" velkost={16} /> Pripravené</span>
          {:else}
            <button class="tl" aria-label="Stiahnuť modely – {j.nazov}" onclick={() => stiahnut(j)}>Stiahnuť</button>
          {/if}
        </div>
      {/each}
    </div>
    {#if p?.text}<p class="male tlmene" role="status">{p.text}</p>{/if}

    <details class="modely">
      <summary>Modely ({p?.modely.filter((m) => m.nainstalovany).length ?? 0} z {p?.modely.length ?? 0} nainštalované)</summary>
      {#each p?.modely ?? [] as m (m.par)}
        <div class="model">
          <div>
            <p class="nazov">{m.nazov} <span class="male tlmene">· {velkost(m.velkost)}</span></p>
            <p class="male tlmene">{m.veta}</p>
            {#if m.z_iris}
              <p class="male tlmene">Používa sa z aplikácie IRIS (len na čítanie) – Kometa ho nestiahne ani nezmaže.</p>
            {:else if !m.nainstalovany && m.rozpracovane > 0 && !m.stahuje}
              <p class="male tlmene">Rozpracované: {velkost(m.rozpracovane)} – stiahnutie bude pokračovať.</p>
            {/if}
            {#if m.chyba}<p class="male chyba">{m.chyba}</p>{/if}
          </div>
          {#if m.nainstalovany && m.z_iris}
            <span class="male tlmene">IRIS</span>
          {:else if (m.nainstalovany || m.rozpracovane > 0) && !m.stahuje && !m.caka}
            <button class="tl tiche" aria-label="Odstrániť model {m.nazov}" onclick={() => odstranit(m)}>Odstrániť</button>
          {:else if !m.nainstalovany && !m.stahuje && !m.caka}
            <span class="male tlmene">Chýba</span>
          {/if}
        </div>
      {/each}
    </details>

    <div class="nastavenie">
      <div>
        <span class="nazov">Priečinok prekladov</span>
        <span class="male tlmene">Sem pôjdu videá s preloženými titulkami, keď je preklad hotový.</span>
      </div>
    </div>
    <div class="priecinok">
      <Ikona meno="priecinok" velkost={20} />
      <span class="cesta vyber-text" title={p?.priecinok}>{p?.priecinok}</span>
      <button class="tl" onclick={zmenitPriecinok}>Zmeniť…</button>
      {#if n.preklad_priecinok}
        <button class="tl tiche" onclick={() => nastav({ preklad_priecinok: '' })}>Predvolený</button>
      {/if}
    </div>
    {#if p?.iny_disk}
      <p class="male upozornenie" role="alert">
        Priečinok prekladov je na inom disku než priečinok sťahovania – presun hotových videí bude kopírovanie
        (pomalšie a na chvíľu treba miesto na oboch diskoch).
      </p>
    {/if}

    <div class="nastavenie">
      <div>
        <label class="nazov" for="preklad-vlakna">Počet vlákien</label>
        <span class="male tlmene">Viac vlákien preloží titulky rýchlejšie, ale viac zaťaží počítač. Procesor má {jadier(jadra)}.</span>
      </div>
      <select
        id="preklad-vlakna"
        class="vyber"
        value={n.preklad_vlakna ?? 0}
        onchange={(e) => nastav({ preklad_vlakna: +e.currentTarget.value })}
      >
        <option value={0}>Automaticky ({predvoleneVlakna} – polovica jadier)</option>
        {#each Array.from({ length: jadra }, (_, i) => i + 1) as v (v)}<option value={v}>{v}</option>{/each}
      </select>
    </div>

    <p class="male tlmene licencia">
      Modely nie sú súčasťou Komety: stiahne ich z vydania IRIS {info?.vydanie ?? ''} do svojho priečinka a overí
      veľkosť aj súčet SHA-256. Ak máš aplikáciu IRIS s rovnakými modelmi, Kometa ich použije a nesťahuje znova.
      RU → CS a RU → EN: OPUS-MT od Jörg Tiedemann a Helsinki-NLP (University of Helsinki); CS → SK: MultiSlav od
      Allegro.com a Laniqo.com. Licencia
      <a href="https://creativecommons.org/licenses/by/4.0/" target="_blank" rel="noreferrer">CC BY 4.0</a>,
      {info?.upravy ?? 'upravené: prevod do formátu IRIS, kvantovanie int8'}.
    </p>
  </div>
</section>

<style>
  section {
    margin-top: var(--s6);
  }
  .blok {
    padding: var(--s5);
  }
  .blok h2 {
    margin-bottom: var(--s4);
  }
  .riadky {
    display: flex;
    flex-direction: column;
    gap: var(--s5);
  }
  .nastavenie,
  .riadok,
  .jazyk,
  .model {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s3) var(--s5);
  }
  .nastavenie > div:first-child,
  .riadok > div:first-child {
    display: flex;
    flex-direction: column;
    gap: 2px;
    max-width: 62ch;
  }
  .nazov {
    font-weight: 600;
  }
  .nastavenie select {
    width: auto;
    min-width: 240px;
  }
  .jazyky {
    display: flex;
    flex-direction: column;
  }
  .jazyk,
  .model {
    padding: var(--s3) 0;
  }
  .jazyk + .jazyk,
  .model + .model {
    border-top: 1px solid var(--line);
  }
  .jazyk .popis,
  .model > div {
    flex: 1;
    min-width: 0;
    max-width: 62ch;
  }
  .znacka {
    margin-left: var(--s2);
    padding: 1px 8px;
    border-radius: 999px;
    background: var(--line);
    font-size: var(--t-s);
    font-weight: 500;
  }
  .modely summary {
    cursor: pointer;
    font-weight: 600;
  }
  .modely[open] summary {
    margin-bottom: var(--s2);
  }
  .chyba {
    color: var(--err);
  }
  .upozornenie {
    color: var(--warn);
  }
  .priecinok {
    display: flex;
    align-items: center;
    gap: var(--s3);
    margin-top: calc(-1 * var(--s3));
    color: var(--accent-ink);
  }
  .cesta {
    flex: 1;
    min-width: 0;
    color: var(--ink);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .stav-ok {
    display: inline-flex;
    gap: var(--s2);
    align-items: center;
    color: var(--ok);
    font-weight: 600;
    white-space: nowrap;
  }
  .lista {
    height: 6px;
    margin: var(--s2) 0 var(--s1);
    border-radius: 3px;
    background: var(--line);
    overflow: hidden;
  }
  .lista span {
    display: block;
    height: 100%;
    background: var(--accent);
    transition: width 0.3s ease;
  }
</style>
