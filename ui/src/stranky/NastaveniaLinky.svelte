<script lang="ts">
  // Nastavenia → Šetrenie linky: koľko linky smie Kometa použiť, kapacita linky a meranie.
  import { app, nastav, ponukniMeranieLinky, skus } from '../lib/app.svelte'
  import { mbit, rychlostText } from '../lib/format'
  import Prepinac from '../components/Prepinac.svelte'
  import Segment from '../components/Segment.svelte'

  const n = $derived(app.nastavenia!)
  const l = $derived(app.stav?.linka)
  let rezim = $state<'podiel' | 'pevna' | 'rozvrh'>(app.nastavenia?.linka_rezim ?? 'podiel')
  $effect(() => {
    rezim = app.nastavenia?.linka_rezim ?? 'podiel'
  })

  const PASMA = [10, 20, 25, 30, 40, 50, 60, 70, 75, 80, 90, 100]
  const pasmo = (p: number) => (p >= 100 ? 'Celá linka' : `${p} % linky`)

  function datum(s: number): string {
    const d = new Date(s * 1000)
    return `${d.getDate()}. ${d.getMonth() + 1}. o ${d.getHours()}:${String(d.getMinutes()).padStart(2, '0')}`
  }

  const kapacita = $derived.by(() => {
    if (!l?.kapacita) return 'Zatiaľ nezmeraná.'
    const t = `${mbit(l.kapacita)} (${rychlostText(l.kapacita)})`
    if (l.zdroj === 'rucne') return `${t} – podľa zmluvy, zadaná ručne.`
    if (l.zdroj === 'meranie' && l.kapacita_cas) return `${t} – zmerané ${datum(l.kapacita_cas)}.`
    return `${t} – odhad z bežného sťahovania.`
  })

  const teraz = $derived.by(() => {
    if (!n.linka_zapnute) return 'Vypnuté – Kometa sťahuje naplno.'
    if (l?.chyba_kapacity) return 'Linka ešte nie je zmeraná – kým ju nezmeraš alebo nezadáš, Kometa sťahuje naplno.'
    const kedy = l?.pasmo === 'den' ? 'Teraz (cez deň)' : l?.pasmo === 'noc' ? 'Teraz (v noci)' : 'Teraz'
    if (l?.strop) return `${kedy}: najviac ${rychlostText(l.strop)}${l.podiel != null ? ` (${l.podiel} % linky)` : ''} pre všetky sťahovania spolu.`
    return `${kedy}: celá linka.`
  })

  const hodiny = $derived(l?.hodiny ?? [])
  const maxHodina = $derived(Math.max(...hodiny, 1))
  const maProfil = $derived(hodiny.some((h) => h > 0))

  function cislo(e: Event): number | null {
    const v = parseFloat((e.currentTarget as HTMLInputElement).value.replace(',', '.'))
    return isFinite(v) ? v : null
  }
</script>

<section class="plocha blok" aria-labelledby="h-linka">
  <h2 id="h-linka">Šetrenie linky</h2>
  <div class="riadky">
    <p class="male tlmene">
      Kometa nevyťaží celú internetovú linku – ostatní doma môžu pracovať aj pozerať. Strop platí pre všetko, čo
      Kometa sťahuje (aj yt-dlp, Jazykové stopy, kurzy, účty a aktualizácie), a zmena platí hneď, aj počas sťahovania.
      Rýchlo ho prepneš aj v bočnom paneli pod rýchlosťou.
    </p>
    <Prepinac
      nazov="Šetriť linku"
      zapnute={n.linka_zapnute ?? false}
      popis={teraz}
      zmena={async (v) => {
        await nastav({ linka_zapnute: v })
        if (v && rezim !== 'pevna') ponukniMeranieLinky()
      }}
    />
    <div class="riadok">
      <div>
        <p class="nazov">Ako obmedziť</p>
        <p class="male tlmene">Časť z kapacity linky, pevná rýchlosť alebo inak cez deň a v noci.</p>
      </div>
      <Segment
        popis="Ako obmedziť"
        bind:hodnota={rezim}
        zmena={(v) => nastav({ linka_rezim: v })}
        moznosti={[
          { id: 'podiel', text: 'Časť linky' },
          { id: 'pevna', text: 'Pevná rýchlosť' },
          { id: 'rozvrh', text: 'Podľa času' },
        ]}
      />
    </div>
    {#if rezim === 'podiel'}
      <div class="nastavenie">
        <div>
          <label class="nazov" for="linka-podiel">Koľko linky smie Kometa použiť</label>
          <span class="male tlmene">Percento z kapacity linky (nižšie). V bočnom paneli sú 75, 50 a 25 %.</span>
        </div>
        <div class="posuvnik">
          <input
            id="linka-podiel"
            type="range"
            min="5"
            max="95"
            step="5"
            value={n.linka_podiel ?? 50}
            onchange={(e) => nastav({ linka_podiel: +(e.currentTarget as HTMLInputElement).value })}
            oninput={(e) => app.nastavenia && (app.nastavenia.linka_podiel = +(e.currentTarget as HTMLInputElement).value)}
          />
          <span class="cisla">{n.linka_podiel ?? 50} %</span>
        </div>
      </div>
    {:else if rezim === 'pevna'}
      <div class="nastavenie">
        <div>
          <label class="nazov" for="linka-mbs">Najvyššia rýchlosť</label>
          <span class="male tlmene">Pre všetky sťahovania Komety spolu.</span>
        </div>
        <div class="hodnota">
          <input
            id="linka-mbs"
            class="pole cislo"
            type="number"
            min="0.1"
            max="1000"
            step="0.5"
            value={n.linka_mbs ?? 5}
            onchange={(e) => {
              const v = cislo(e)
              if (v != null) nastav({ linka_mbs: v })
            }}
          />
          <span>MB/s</span>
          <span class="male tlmene">({mbit((n.linka_mbs ?? 5) * 1048576)})</span>
        </div>
      </div>
    {:else}
      <div class="nastavenie">
        <div>
          <span class="nazov">Cez deň</span>
          <span class="male tlmene">Od – do; inokedy platí noc. Rovnaký začiatok a koniec = celý deň.</span>
        </div>
        <div class="hodnota">
          <input
            class="pole cas"
            type="time"
            aria-label="Deň od"
            value={n.linka_den_od ?? '07:00'}
            onchange={(e) => nastav({ linka_den_od: e.currentTarget.value })}
          />
          <span>–</span>
          <input
            class="pole cas"
            type="time"
            aria-label="Deň do"
            value={n.linka_den_do ?? '23:00'}
            onchange={(e) => nastav({ linka_den_do: e.currentTarget.value })}
          />
          <select
            class="vyber"
            aria-label="Cez deň"
            value={n.linka_den ?? 50}
            onchange={(e) => nastav({ linka_den: +e.currentTarget.value })}
          >
            {#each PASMA as p (p)}<option value={p}>{pasmo(p)}</option>{/each}
          </select>
        </div>
      </div>
      <div class="nastavenie">
        <div>
          <label class="nazov" for="linka-noc">V noci</label>
          <span class="male tlmene">Keď doma nikto nepozerá, Kometa môže sťahovať naplno.</span>
        </div>
        <select
          id="linka-noc"
          class="vyber"
          value={n.linka_noc ?? 100}
          onchange={(e) => nastav({ linka_noc: +e.currentTarget.value })}
        >
          {#each PASMA as p (p)}<option value={p}>{pasmo(p)}</option>{/each}
        </select>
      </div>
    {/if}

    <div class="kapacita">
      <div class="riadok">
        <div>
          <p class="nazov">Kapacita linky</p>
          <p class="male" role="status">{kapacita}</p>
          {#if l?.meria}
            <div
              class="lista"
              role="progressbar"
              aria-label="Meranie linky"
              aria-valuemin="0"
              aria-valuemax="100"
              aria-valuenow={Math.round(l.meria.podiel * 100)}
            >
              <span style:width="{Math.round(l.meria.podiel * 100)}%"></span>
            </div>
            <p class="male tlmene">Meriam… {mbit(l.meria.rychlost)}</p>
          {:else if l?.sprava}
            <p class="male tlmene">{l.sprava}</p>
          {/if}
        </div>
        <button class="tl" onclick={() => skus('linka_zmerat')} disabled={!!l?.meria}>
          {l?.meria ? 'Meriam…' : 'Zmerať teraz'}
        </button>
      </div>
      <p class="male tlmene">
        Meranie trvá asi 10 sekúnd: Kometa stiahne testovací súbor z verejného servera (Hetzner alebo OVH – podľa
        rýchlosti linky zvyčajne 100 až 400 MB) a jej sťahovania medzitým počkajú. Na mobilnom internete s limitom dát
        zadaj radšej rýchlosť ručne. Kometa sa učí aj z bežného sťahovania – na to nič navyše nesťahuje.
      </p>
      <div class="nastavenie">
        <div>
          <label class="nazov" for="linka-kapacita">Rýchlosť podľa zmluvy</label>
          <span class="male tlmene">V Mbit/s; 0 = Kometa ju zistí sama (meraním a z bežného sťahovania).</span>
        </div>
        <div class="hodnota">
          <input
            id="linka-kapacita"
            class="pole cislo"
            type="number"
            min="0"
            step="1"
            value={n.linka_kapacita ?? 0}
            onchange={(e) => {
              const v = cislo(e)
              if (v != null) nastav({ linka_kapacita: Math.max(0, v) })
            }}
          />
          <span>Mbit/s</span>
        </div>
      </div>
      <Prepinac
        nazov="Merať linku samo v noci"
        zapnute={n.linka_merat_v_noci ?? false}
        popis="Medzi 2:00 a 5:00, keď Kometa beží a nič nesťahuje – najviac raz za tri noci. V noci je linka najmenej vyťažená, meranie je najpresnejšie."
        zmena={(v) => nastav({ linka_merat_v_noci: v })}
      />
      {#if maProfil}
        <div class="profil">
          <p class="nazov">Najvyššia rýchlosť počas dňa</p>
          <div class="stlpce" aria-hidden="true">
            {#each hodiny as h, i (i)}
              <span style:height="{Math.max(2, (h / maxHodina) * 100)}%" class:prazdne={!h} title="{i}:00 – {h ? mbit(h) : 'bez údajov'}"></span>
            {/each}
          </div>
          <div class="os male tlmene" aria-hidden="true"><span>0 h</span><span>6</span><span>12</span><span>18</span><span>24</span></div>
          {#if l?.noc && l?.den}
            <p class="male">
              V noci {mbit(l.noc)}, cez deň {mbit(l.den)}{l.odporucanie
                ? ` – cez deň odporúčam Komete nechať ${l.odporucanie} % linky.`
                : '.'}
            </p>
            {#if l.odporucanie}
              <button
                class="tl"
                onclick={() =>
                  nastav({ linka_zapnute: true, linka_rezim: 'rozvrh', linka_den: l?.odporucanie ?? 50, linka_noc: 100 })}
              >
                Použiť: cez deň {l.odporucanie} %, v noci celá linka
              </button>
            {/if}
          {/if}
        </div>
      {/if}
      {#if l?.kapacita || maProfil || l?.merania?.length}
        <button class="tl tiche zabudnut" onclick={() => skus('linka_zabudnut')}>Zabudnúť namerané rýchlosti</button>
      {/if}
    </div>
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
  .riadky,
  .kapacita {
    display: flex;
    flex-direction: column;
    gap: var(--s5);
  }
  .kapacita {
    padding-top: var(--s4);
    border-top: 1px solid var(--line);
  }
  .nastavenie,
  .riadok {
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
  .posuvnik,
  .hodnota {
    display: flex;
    align-items: center;
    gap: var(--s2);
  }
  .posuvnik span {
    min-width: 44px;
    font: 650 var(--t-l) / 1 var(--font-display);
  }
  input[type='range'] {
    width: 200px;
    accent-color: var(--accent);
  }
  .pole.cislo {
    width: 96px;
  }
  .pole.cas {
    width: 110px;
  }
  .lista {
    height: 6px;
    margin-top: var(--s2);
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
  .profil {
    display: flex;
    flex-direction: column;
    gap: var(--s2);
  }
  .stlpce {
    display: grid;
    grid-template-columns: repeat(24, 1fr);
    align-items: end;
    gap: 2px;
    height: 64px;
  }
  .stlpce span {
    border-radius: 2px 2px 0 0;
    background: var(--accent);
  }
  .stlpce span.prazdne {
    background: var(--line);
  }
  .os {
    display: flex;
    justify-content: space-between;
  }
  .zabudnut {
    align-self: flex-start;
  }
</style>
