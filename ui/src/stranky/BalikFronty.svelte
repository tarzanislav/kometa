<script lang="ts">
  // Balík vo fronte: časti jedného rozdeleného archívu ako jedna položka – súčtový priebeh,
  // jedno heslo, rozbalenie do jedného priečinka a rozbaľovací zoznam častí.
  import { app, skus, toast } from '../lib/app.svelte'
  import { pocet, velkost } from '../lib/format'
  import type { Balik, Polozka } from '../lib/typy'
  import Ikona from '../components/Ikona.svelte'
  import Kometa from '../components/Kometa.svelte'
  import Menu from '../components/Menu.svelte'
  import PolozkaFronty from './PolozkaFronty.svelte'

  let {
    b,
    casti,
    vybrane,
    prepni,
    prepniViac,
  }: {
    b: Balik
    casti: Polozka[]
    vybrane: string[]
    prepni: (id: string) => void
    prepniViac: (ids: string[], zapnut: boolean) => void
  } = $props()

  let otvoreny = $state(false)
  let vopred = $state(false)
  let heslo = $state('')

  const ids = $derived(casti.map((p) => p.id))
  const vsetkyVybrane = $derived(ids.length > 0 && ids.every((i) => vybrane.includes(i)))
  const hotovych = $derived(casti.filter((p) => p.stav === 'hotovo').length)
  const stahuje = $derived(casti.some((p) => p.stav === 'stahuje'))
  const caka = $derived(casti.some((p) => p.stav === 'caka'))
  const pauza = $derived(casti.some((p) => p.stav === 'pauza'))
  const chyby = $derived(casti.filter((p) => p.stav === 'chyba'))
  const vsetkoHotove = $derived(hotovych === casti.length)
  const sHeslom = $derived(casti.length > 0 && casti.every((p) => p.s_heslom))
  // veľkosť a priebeh spolu (len časti, ktorých veľkosť je známa)
  const celkom = $derived(casti.reduce((s, p) => s + (p.celkom ?? 0), 0))
  const hotovo = $derived(casti.reduce((s, p) => s + (p.stav === 'hotovo' ? (p.celkom ?? p.hotovo) : p.hotovo), 0))
  const podiel = $derived(celkom ? Math.min(1, hotovo / celkom) : null)
  // rozbalenie balíka je pri prvej časti; „čaká“ (chýba časť) môže byť pri ktorejkoľvek
  const prva = $derived(casti[0])
  const rozb = $derived(
    prva?.rozbalenie && prva.rozbalenie.stav !== 'cast'
      ? prva.rozbalenie
      : (casti.find((p) => p.rozbalenie?.stav === 'caka')?.rozbalenie ?? null),
  )

  async function ulozitHeslo(h: string) {
    const n = await skus<number>('nastavit_heslo', ids, h)
    if (n == null) return
    vopred = false
    heslo = ''
    toast(h ? 'Heslo je uložené pre celý balík.' : 'Heslo balíka je odstránené.', 'ok')
  }
</script>

<article class="balik" class:vybrana={vsetkyVybrane} aria-label="Balík {b.meno}">
  <div class="riadok">
    <input
      type="checkbox"
      class="volba"
      checked={vsetkyVybrane}
      onchange={(e) => prepniViac(ids, e.currentTarget.checked)}
      aria-label="Označiť balík {b.meno}"
    />
    <div class="nahlad"><Ikona meno="balik" velkost={22} /></div>
    <div class="hlavne">
      <h3 title={b.meno}>{b.meno}</h3>
      <div class="meta">
        <span class="stitok">Balík {b.druh}</span>
        <span>{pocet(casti.length, 'časť', 'časti', 'častí')}</span>
        {#if celkom}<span class="cisla">{vsetkoHotove ? velkost(celkom) : `${velkost(hotovo)} z ${velkost(celkom)}`}</span>{/if}
        {#if sHeslom && !vsetkoHotove}
          <span class="s-heslom" title="Heslo je zadané pre celý balík"><Ikona meno="zamok" velkost={13} /> S heslom</span>
        {/if}
      </div>
      {#if b.chybajuce.length && !vsetkoHotove}
        <p class="upozornenie">
          <Ikona meno="pozor" velkost={15} />
          Chýba {b.chybajuce.length === 1 ? 'časť' : 'časti'} {b.chybajuce.join(', ')} – skopíruj odkaz, Kometa ju pridá do balíka.
        </p>
      {/if}
      {#if vopred}
        <form
          class="heslo"
          onsubmit={(e) => {
            e.preventDefault()
            if (heslo.trim()) ulozitHeslo(heslo.trim())
          }}
        >
          <input
            class="pole"
            type="text"
            autocomplete="off"
            spellcheck="false"
            bind:value={heslo}
            placeholder="Heslo pre celý balík"
            aria-label="Heslo pre celý balík"
          />
          <button class="tl hlavne" disabled={!heslo.trim()}>Uložiť</button>
          {#if sHeslom}<button type="button" class="tl tiche" onclick={() => ulozitHeslo('')}>Odstrániť</button>{/if}
        </form>
      {/if}
      {#if !vsetkoHotove && (stahuje || caka || pauza)}
        <div class="priebeh">
          <Kometa hodnota={podiel} stav={stahuje ? 'bezi' : pauza && !caka ? 'pauza' : 'caka'} popis="Priebeh sťahovania balíka" />
        </div>
      {/if}
      {#if chyby.length}
        <p class="chyba">
          Nepodarilo sa: {chyby.map((p) => p.nazov || p.url).join(', ')} – {chyby[0].chyba}
        </p>
      {/if}
      {#if rozb && hotovych > 0}
        <div class="archiv {rozb.stav}">
          <Ikona meno={rozb.stav === 'heslo' ? 'zamok' : 'balik'} velkost={15} />
          {#if rozb.stav === 'bezi' || rozb.stav === 'prerusene'}
            <span>Rozbaľujem balík{rozb.podiel != null ? ` (${Math.floor(rozb.podiel * 100)} %)` : '…'}</span>
            <div class="priebeh-archivu"><Kometa hodnota={rozb.podiel ?? null} stav="bezi" popis="Priebeh rozbaľovania" /></div>
          {:else if rozb.stav === 'hotovo'}
            <span>{rozb.text}{rozb.ciel ? ` → ${rozb.ciel}` : ''}</span>
          {:else if rozb.stav === 'vypnute'}
            <span>Balík je stiahnutý</span>
            <button class="tl male-tl" onclick={() => skus('rozbalit', prva.id)}>Rozbaliť</button>
          {:else if rozb.stav === 'heslo'}
            <span>{rozb.text}</span>
            <form
              class="heslo"
              onsubmit={(e) => {
                e.preventDefault()
                if (heslo) ulozitHeslo(heslo)
              }}
            >
              <input class="pole" type="password" bind:value={heslo} placeholder="Heslo k balíku" aria-label="Heslo k balíku" />
              <button class="tl hlavne" disabled={!heslo}>Rozbaliť</button>
            </form>
          {:else if rozb.stav === 'chyba'}
            <span class="chyba">{rozb.text}</span>
            <button class="tl male-tl" onclick={() => skus('rozbalit', prva.id)}>Skúsiť znova</button>
          {:else}
            <span>{rozb.text}</span>
          {/if}
        </div>
      {/if}
    </div>
    <div class="vpravo">
      {#if vsetkoHotove}
        <span class="stav ok"><Ikona meno="fajka" velkost={16} /> Hotovo</span>
      {:else if stahuje}
        <span class="stav">Sťahuje sa</span>
        <span class="male tlmene cisla">{hotovych} / {casti.length} hotové</span>
      {:else if chyby.length}
        <span class="stav err">Nepodarilo sa</span>
      {:else if pauza && !caka}
        <span class="stav pauza">Pozastavené</span>
      {:else}
        <span class="stav">Čaká</span>
        <span class="male tlmene cisla">{hotovych} / {casti.length} hotové</span>
      {/if}
    </div>
    <div class="akcie">
      {#if !vsetkoHotove}
        <button
          class="tl ikona"
          class:zapnute={sHeslom}
          title={sHeslom ? 'Zmeniť heslo balíka' : 'Heslo pre celý balík'}
          aria-label={sHeslom ? 'Zmeniť heslo balíka' : 'Heslo pre celý balík'}
          aria-expanded={vopred}
          onclick={() => (vopred = !vopred)}
        >
          <Ikona meno="zamok" />
        </button>
      {/if}
      {#if stahuje || caka}
        <button class="tl ikona" title="Pozastaviť balík" aria-label="Pozastaviť balík" onclick={() => skus('pozastavit', ids)}>
          <Ikona meno="pauza" />
        </button>
      {:else if pauza || chyby.length}
        <button class="tl ikona" title="Pokračovať" aria-label="Pokračovať v balíku" onclick={() => skus('spustit', ids)}>
          <Ikona meno="play" />
        </button>
      {/if}
      {#if hotovych}
        <button class="tl ikona" title="Otvoriť priečinok" aria-label="Otvoriť priečinok" onclick={() => skus('otvorit', prva.id)}>
          <Ikona meno="priecinok" />
        </button>
      {/if}
      <Menu
        popis="Odstrániť balík"
        ikona="kos"
        trieda="tl ikona nebezpecne"
        polozky={[
          { text: 'Odstrániť balík zo zoznamu (súbory ostanú)', ikona: 'zavriet' as const, akcia: () => skus('odstranit', ids) },
          ...(hotovych
            ? [
                {
                  text: 'Odstrániť aj stiahnuté časti…',
                  ikona: 'kos' as const,
                  nebezpecne: true,
                  akcia: () => (app.dialog = { druh: 'zmazat', co: 'subory', ids }),
                },
              ]
            : []),
        ]}
      />
    </div>
  </div>
  <button class="casti-tl" aria-expanded={otvoreny} onclick={() => (otvoreny = !otvoreny)}>
    <Ikona meno={otvoreny ? 'hore' : 'dole'} velkost={14} />
    {otvoreny ? 'Skryť časti' : `Časti (${casti.length})`}
  </button>
  {#if otvoreny}
    <div class="casti">
      {#each casti as p (p.id)}
        <PolozkaFronty {p} vBaliku vybrana={vybrane.includes(p.id)} prepni={() => prepni(p.id)} />
      {/each}
    </div>
  {/if}
</article>

<style>
  .balik {
    border-radius: var(--r-panel);
    padding: var(--s3);
    transition: background-color 0.15s;
  }
  .balik:hover,
  .balik:focus-within {
    background: var(--panel);
  }
  .balik.vybrana {
    background: var(--accent-soft);
  }
  .riadok {
    display: grid;
    grid-template-columns: auto auto minmax(0, 1fr) auto auto;
    align-items: center;
    gap: var(--s4);
  }
  .volba {
    width: 18px;
    height: 18px;
    accent-color: var(--accent);
    cursor: pointer;
  }
  .nahlad {
    display: grid;
    place-items: center;
    width: 72px;
    aspect-ratio: 16 / 9;
    border-radius: 8px;
    background: linear-gradient(135deg, var(--accent-soft), var(--sunken) 75%);
    color: var(--accent-ink);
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
  .meta {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: var(--s2) var(--s3);
    color: var(--ink-2);
    font-size: var(--t-s);
  }
  .s-heslom {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    color: var(--accent);
    font-weight: 600;
  }
  .upozornenie {
    display: flex;
    align-items: center;
    gap: var(--s2);
    color: var(--warn, var(--ink-2));
    font-size: var(--t-s);
  }
  .chyba {
    color: var(--err);
    font-size: var(--t-s);
  }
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
  .vpravo {
    display: flex;
    flex-direction: column;
    align-items: flex-end;
    gap: 2px;
    min-width: 110px;
    text-align: right;
  }
  .stav {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    font-weight: 650;
    font-size: var(--t-s);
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
  }
  .zapnute {
    color: var(--accent);
  }
  .casti-tl {
    display: inline-flex;
    align-items: center;
    gap: var(--s1);
    margin: var(--s2) 0 0 calc(18px + 72px + 2 * var(--s4));
    padding: 2px var(--s2);
    border-radius: 6px;
    color: var(--ink-2);
    font-size: var(--t-s);
  }
  .casti-tl:hover {
    color: var(--ink);
    background: var(--sunken);
  }
  .casti {
    margin: var(--s2) 0 0 var(--s6);
    padding-left: var(--s3);
    border-left: 2px solid var(--line, var(--sunken));
  }
</style>
