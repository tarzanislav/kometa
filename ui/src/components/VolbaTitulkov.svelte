<script lang="ts">
  // Titulky: vypnuté, k jazykom zvuku, alebo vybrané jazyky (len CZ, SK, EN a originál).
  import Prepinac from './Prepinac.svelte'
  import Segment from './Segment.svelte'

  type Rezim = 'vypnute' | 'jazyky' | 'vybrane'
  let {
    titulky = $bindable<Rezim>('vypnute'),
    auto = $bindable(false),
    jazyky = $bindable<string[]>(['cs', 'sk', 'en']),
    original = $bindable(true),
    srt = $bindable(false),
    mp4 = false,
  }: { titulky?: Rezim; auto?: boolean; jazyky?: string[]; original?: boolean; srt?: boolean; mp4?: boolean } =
    $props()

  const PONUKA: [string, string][] = [
    ['cs', 'CZ'],
    ['sk', 'SK'],
    ['en', 'EN'],
  ]

  function prepniJazyk(kod: string, zapnut: boolean) {
    const s = new Set(jazyky)
    if (zapnut) s.add(kod)
    else s.delete(kod)
    jazyky = PONUKA.map(([k]) => k).filter((k) => s.has(k))
  }

  function zmenRezim(r: Rezim) {
    // vybrané jazyky bez automatických titulkov by takmer vždy ostali prázdne (preklad je automatický)
    if (r === 'vybrane') auto = true
  }
</script>

<div class="titulky">
  <span class="popis">Titulky</span>
  <Segment
    popis="Titulky"
    bind:hodnota={titulky}
    zmena={zmenRezim}
    moznosti={[
      { id: 'vypnute', text: 'Bez titulkov' },
      { id: 'jazyky', text: 'K jazykom zvuku' },
      { id: 'vybrane', text: 'CZ, SK, EN' },
    ]}
  />
  {#if titulky === 'vybrane'}
    <div class="jazyky" role="group" aria-label="Jazyky titulkov">
      {#each PONUKA as [kod, text] (kod)}
        <label class="volba">
          <input
            type="checkbox"
            checked={jazyky.includes(kod)}
            onchange={(e) => prepniJazyk(kod, (e.currentTarget as HTMLInputElement).checked)}
          />
          {text}
        </label>
      {/each}
      <label class="volba">
        <input type="checkbox" bind:checked={original} />
        Originál
      </label>
    </div>
    <p class="male tlmene">
      Titulky v týchto jazykoch, vložené do súboru ako samostatné stopy s jazykom{mp4
        ? ' (titulky MP4 – prehrajú ich aj telefóny a televízory)'
        : ''}. Najprv od autora videa, inak automatický preklad YouTube; jazyk originálu sa neprekladá.
      Keď zvuk nie je v jazyku titulkov, prvé titulky sa v prehrávači zapnú samy.
    </p>
  {:else if titulky === 'jazyky'}
    <p class="male tlmene">
      Ku každému jazyku zvuku (CZ, SK, EN a originál) titulky v tom istom jazyku, vložené do súboru{mp4
        ? ' ako titulky MP4 (prehrajú ich aj telefóny a televízory)'
        : ''} – predvolene vypnuté, zapneš ich v prehrávači.
    </p>
  {/if}
  {#if titulky !== 'vypnute'}
    <Prepinac
      nazov="Aj automatické titulky"
      bind:zapnute={auto}
      popis="Keď autor videa titulky nedal, použijú sa automatické od YouTube (rozpoznaná reč originálu alebo preklad YouTube). YouTube preklad niekedy odmietne – video sa vtedy uloží bez neho."
    />
    <Prepinac nazov="Titulky aj ako .srt" bind:zapnute={srt} popis="Okrem vloženia do súboru aj vedľa videa (video.cs.srt…)." />
  {/if}
</div>

<style>
  .titulky {
    display: flex;
    flex-direction: column;
    gap: var(--s2);
  }
  .jazyky {
    display: flex;
    flex-wrap: wrap;
    gap: var(--s3);
  }
  .volba {
    display: inline-flex;
    align-items: center;
    gap: var(--s1);
    cursor: pointer;
  }
</style>
