<script lang="ts">
  // Šetrenie linky v bočnom paneli: rýchle prepnutie z každej karty, platí hneď.
  import { app, nastav, ponukniMeranieLinky, skus } from '../lib/app.svelte'
  import { rychlostText } from '../lib/format'
  import Ikona from './Ikona.svelte'

  const l = $derived(app.stav?.linka)
  const n = $derived(app.nastavenia)
  let otvorene = $state(false)

  const moznosti = [
    { id: 'vyp', text: 'Vyp' },
    { id: '75', text: '75 %' },
    { id: '50', text: '50 %' },
    { id: '25', text: '25 %' },
  ]

  // voľba v rýchlom prepínači; iné nastavenie (pevná rýchlosť, podľa času, vlastné %) = „ine“
  const volba = $derived.by(() => {
    if (!n?.linka_zapnute) return 'vyp'
    const p = n.linka_podiel ?? 50
    return (n.linka_rezim ?? 'podiel') === 'podiel' && [25, 50, 75].includes(p) ? String(p) : 'ine'
  })

  const ine = $derived.by(() => {
    if (!n) return ''
    if (n.linka_rezim === 'pevna') return `Pevná rýchlosť ${String(n.linka_mbs ?? 5).replace('.', ',')} MB/s`
    if (n.linka_rezim === 'rozvrh') {
      const t = (p?: number) => (!p || p >= 100 ? 'celá linka' : `${p} %`)
      return `Podľa času: cez deň ${t(n.linka_den)}, v noci ${t(n.linka_noc)}`
    }
    return `${n.linka_podiel ?? 50} % linky`
  })

  const hodnota = $derived.by(() => {
    if (!n?.linka_zapnute) return 'vypnuté'
    if (l?.meria) return 'meriam…'
    if (l?.chyba_kapacity) return 'nezmeraná'
    if (l?.strop) return `${l.podiel != null ? `${l.podiel} % · ` : ''}${rychlostText(l.strop)}`
    return 'celá linka'
  })

  async function vyber(id: string) {
    if (id === 'vyp') return nastav({ linka_zapnute: false })
    await nastav({ linka_zapnute: true, linka_rezim: 'podiel', linka_podiel: +id })
    ponukniMeranieLinky()
  }

  function doNastaveni() {
    app.stranka = 'nastavenia'
    setTimeout(() => document.getElementById('h-linka')?.scrollIntoView({ block: 'start' }), 60)
  }
</script>

<div class="linka">
  <button
    class="hlava"
    class:zapnute={n?.linka_zapnute}
    aria-expanded={otvorene}
    aria-controls="linka-volby"
    title="Šetrenie linky – koľko internetovej linky smie Kometa použiť"
    onclick={() => (matchMedia('(max-width: 900px)').matches ? doNastaveni() : (otvorene = !otvorene))}
  >
    <Ikona meno="linka" velkost={16} />
    <span class="nazov">Šetrenie linky</span>
    <span class="hodnota cisla">{hodnota}</span>
  </button>
  {#if otvorene}
    <div id="linka-volby" class="volby">
      <div class="segment" role="radiogroup" aria-label="Šetrenie linky">
        {#each moznosti as m (m.id)}
          <button type="button" role="radio" aria-checked={volba === m.id} onclick={() => vyber(m.id)}>{m.text}</button>
        {/each}
      </div>
      {#if volba === 'ine'}
        <p class="male tlmene">{ine}</p>
      {/if}
      {#if n?.linka_zapnute && l?.chyba_kapacity}
        <p class="male">Linka ešte nie je zmeraná – percentá sa dajú použiť až potom.</p>
        <button class="tl male" onclick={() => skus('linka_zmerat')} disabled={!!l?.meria}>
          {l?.meria ? 'Meriam…' : 'Zmerať linku (asi 10 s)'}
        </button>
      {/if}
      <button class="odkaz male" onclick={doNastaveni}>Viac v Nastaveniach</button>
    </div>
  {/if}
</div>

<style>
  .linka {
    display: flex;
    flex-direction: column;
    gap: var(--s2);
    padding: 0 var(--s1);
  }
  .hlava {
    display: flex;
    align-items: center;
    gap: var(--s2);
    width: 100%;
    padding: var(--s2);
    border: 0;
    border-radius: var(--r-ctl);
    background: transparent;
    color: var(--muted);
    font: 600 var(--t-s) / 1.2 var(--font-text);
    text-align: left;
    cursor: pointer;
  }
  .hlava:hover {
    background: var(--sunken);
    color: var(--ink);
  }
  .hlava.zapnute {
    color: var(--accent-ink);
  }
  .nazov {
    flex: 1;
    white-space: nowrap;
  }
  .hodnota {
    white-space: nowrap;
    font-size: 11.5px;
  }
  .volby {
    display: flex;
    flex-direction: column;
    gap: var(--s2);
    padding: 0 var(--s1) var(--s1);
  }
  .segment {
    display: grid;
    grid-template-columns: repeat(4, 1fr);
    gap: 2px;
    padding: 3px;
    border-radius: calc(var(--r-ctl) + 2px);
    background: var(--sunken);
  }
  .segment button {
    height: 28px;
    padding: 0;
    border: 0;
    border-radius: var(--r-ctl);
    background: transparent;
    color: var(--muted);
    font: 600 12px / 1 var(--font-text);
    white-space: nowrap;
    cursor: pointer;
  }
  .segment button:hover {
    color: var(--ink);
  }
  .segment button[aria-checked='true'] {
    background: var(--raised);
    color: var(--ink);
    box-shadow: var(--shadow-soft);
  }
  .odkaz {
    align-self: flex-start;
    padding: 0;
    border: 0;
    background: none;
    color: var(--accent-ink);
    cursor: pointer;
    text-decoration: underline;
  }
  /* úzke okno: len ikona (voľby sú v Nastaveniach) */
  @media (max-width: 900px) {
    .nazov,
    .hodnota,
    .volby {
      display: none;
    }
    .hlava {
      justify-content: center;
    }
  }
</style>
