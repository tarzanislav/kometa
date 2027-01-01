<script lang="ts">
  // Nastavenia → Titulky z dabingu: presný alebo rýchly prepis, modely na prepis reči (stiahnuť,
  // pokračovať, zmazať) a úspornejšie modely pri malej pamäti.
  import { app, nastav, skus } from '../lib/app.svelte'
  import { velkost } from '../lib/format'
  import type { ModelReci } from '../lib/typy'
  import Ikona from '../components/Ikona.svelte'
  import Prepinac from '../components/Prepinac.svelte'
  import Segment from '../components/Segment.svelte'

  const r = $derived(app.stav?.rec)
  const modely = $derived(r?.modely ?? [])
  let rezim = $state<'presny' | 'rychly'>(app.nastavenia?.rec_rezim ?? 'presny')
  let potvrdit = $state('')
  $effect(() => {
    rezim = app.nastavenia?.rec_rezim ?? 'presny'
  })

  const model = (id: string) => modely.find((m) => m.id === id)
  const stahovatelne = (ids: string[]) => ids.map(model).filter((m): m is ModelReci => !!m?.zverejneny)
  const zostavaStiahnut = (ids: string[]) =>
    velkost(stahovatelne(ids).reduce((s, m) => s + m.velkost - m.rozpracovane, 0))
  const podiel = (m: ModelReci) => Math.round(Math.min(1, m.stiahnute / (m.velkost || 1)) * 100)

  async function odstranit(m: ModelReci) {
    potvrdit = ''
    await skus('rec_odstranit', m.id)
  }
</script>

<section class="plocha blok" aria-labelledby="h-rec">
  <h2 id="h-rec">Titulky z dabingu</h2>
  <div class="riadky">
    <p class="male tlmene">
      Kometa vie z českého alebo slovenského dabingu vytvoriť titulky. Potrebuje na to modely na prepis reči, ktoré sa
      stiahnu raz. Potom všetko beží bez internetu – zvuk ani text z tvojho počítača neodchádza.
    </p>
    <div class="riadok">
      <div>
        <p class="nazov">Spôsob prepisu</p>
        <p class="male tlmene">
          Presný počúva dabing viacerými modelmi a výsledky porovná; často trvá dlhšie než samo video. Rýchly použije jeden
          model – je mnohonásobne rýchlejší, ale má viac chýb.
        </p>
      </div>
      <Segment
        popis="Spôsob prepisu"
        bind:hodnota={rezim}
        zmena={(v) => nastav({ rec_rezim: v })}
        moznosti={[
          { id: 'presny', text: 'Presný (odporúčané)' },
          { id: 'rychly', text: 'Rýchly' },
        ]}
      />
    </div>
    {#if r?.malo_pamate || app.nastavenia?.rec_usporny}
      <Prepinac
        nazov="Úsporné modely pre počítač s menšou pamäťou"
        zapnute={app.nastavenia?.rec_usporny ?? false}
        popis="Tento počítač má málo pamäte. Úsporné modely jej potrebujú menej, prepis je o niečo menej presný."
        zmena={(v) => nastav({ rec_usporny: v })}
      />
    {/if}

    {#each r?.jazyky ?? [] as j (j.kod)}
      <div class="jazyk" role="group" aria-label="Modely – {j.nazov}">
        <div class="riadok">
          <div>
            <p class="nazov">{j.nazov}</p>
            {#if r?.procesor === false || (!j.pripraveny && !stahovatelne(j.chyba).length)}<p class="male tlmene">{j.prekazka}</p>{/if}
          </div>
          {#if r?.procesor === false}
            <span class="male tlmene">Na tomto počítači nepôjde</span>
          {:else if j.pripraveny}
            <span class="stav-ok"><Ikona meno="fajka" velkost={16} /> Pripravené</span>
          {:else if stahovatelne(j.chyba).some((m) => m.stahuje || m.caka)}
            <button class="tl tiche" onclick={() => skus('rec_zrusit')}>Zastaviť sťahovanie</button>
          {:else if j.chyba.some((id) => model(id)?.overuje)}
            <span class="male tlmene">Overujem modely na disku…</span>
          {:else if stahovatelne(j.chyba).length}
            <button class="tl" onclick={() => skus('rec_stiahnut', stahovatelne(j.chyba).map((m) => m.id))}>
              {stahovatelne(j.chyba).some((m) => m.rozpracovane) ? 'Pokračovať v sťahovaní' : 'Stiahnuť'} ({zostavaStiahnut(j.chyba)})
            </button>
          {/if}
        </div>
        {#each modely.filter((m) => m.jazyk === j.kod) as m (m.id)}
          <div class="model">
            <div>
              <p>
                <span class="nazov">{m.nazov}</span>
                <span class="male tlmene">· {velkost(m.velkost)}{j.potrebne.includes(m.id) ? '' : ' · pri tomto nastavení netreba'}</span>
              </p>
              <p class="male tlmene">
                {m.autori} · {m.licencia} · {m.uprava} · pôvod
                <a href={m.stranka} target="_blank" rel="noreferrer">{m.povod}</a>
              </p>
              {#if m.stahuje}
                <div class="lista" role="progressbar" aria-label="Sťahovanie – {m.nazov}" aria-valuemin="0" aria-valuemax="100"
                  aria-valuenow={podiel(m)}><span style:width="{podiel(m)}%"></span></div>
                <p class="male tlmene">
                  {m.overuje ? 'Overujem súbor (SHA-256)…' : `${velkost(m.stiahnute) || '0 B'} z ${velkost(m.velkost)}`}
                </p>
              {:else if m.caka}
                <p class="male tlmene">Čaká na stiahnutie…</p>
              {:else if !m.nainstalovany && m.rozpracovane}
                <p class="male tlmene">Stiahnuté {velkost(m.rozpracovane)} – bude sa pokračovať.</p>
              {/if}
              {#if m.chyba}<p class="male chyba">{m.chyba}</p>{/if}
            </div>
            {#if (m.nainstalovany || m.rozpracovane) && !m.stahuje && !m.caka}
              {#if potvrdit === m.id}
                <span class="tlacidla" role="alertdialog" aria-label="Zmazať model {m.nazov}">
                  <button class="tl nebezpecne" onclick={() => odstranit(m)}>Áno, zmazať</button>
                  <button class="tl tiche" onclick={() => (potvrdit = '')}>Nie</button>
                </span>
              {:else}
                <span class="tlacidla">
                  {#if m.nainstalovany}<span class="stav-ok male"><Ikona meno="fajka" velkost={14} /> Na disku</span>{/if}
                  <button class="tl tiche" aria-label="Zmazať model {m.nazov}" onclick={() => (potvrdit = m.id)}>Zmazať</button>
                </span>
              {/if}
            {:else if !m.zverejneny}
              <span class="male tlmene">Zatiaľ nezverejnený</span>
            {/if}
          </div>
        {/each}
      </div>
    {/each}
    {#if r?.text}<p class="male tlmene" role="status">{r.text}</p>{/if}
    <details>
      <summary>Mám súbor s modelom už stiahnutý</summary>
      <p class="male tlmene">
        Skopíruj ho s pôvodným názvom do priečinka modelov a daj Skontrolovať. Kometa ho použije, len ak presne sedí jeho
        veľkosť a kontrolný súčet.
      </p>
      <p class="male vyber-text">{r?.priecinok}</p>
      <div class="tlacidla">
        <button class="tl" onclick={() => skus('rec_priecinok_otvorit')}><Ikona meno="priecinok" velkost={16} /> Otvoriť priečinok</button>
        <button class="tl" onclick={() => skus('rec_zistit')}>Skontrolovať</button>
      </div>
    </details>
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
  .riadky > p {
    max-width: 75ch;
  }
  .riadok,
  .model {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    justify-content: space-between;
    gap: var(--s3) var(--s5);
  }
  .riadok > div:first-child {
    max-width: 62ch;
  }
  .nazov {
    font-weight: 600;
  }
  .jazyk {
    padding-top: var(--s3);
    border-top: 1px solid var(--line);
  }
  .model {
    padding: var(--s3) 0 0 var(--s4);
  }
  .model > div {
    flex: 1;
    min-width: 0;
    max-width: 62ch;
  }
  .tlacidla {
    display: inline-flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2) var(--s3);
  }
  .stav-ok {
    display: inline-flex;
    gap: var(--s2);
    align-items: center;
    color: var(--ok);
    font-weight: 600;
    white-space: nowrap;
  }
  .chyba {
    color: var(--err);
  }
  summary {
    cursor: pointer;
    font-weight: 600;
  }
  details > * + * {
    margin-top: var(--s2);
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
