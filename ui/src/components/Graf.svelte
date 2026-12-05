<script lang="ts">
  // Graf rýchlosti za posledných 90 sekúnd; prerušovaná čiara = strop šetrenia linky.
  let { body, strop = null }: { body: number[]; strop?: number | null } = $props()

  const W = 90
  const H = 28
  const cesty = $derived.by(() => {
    const n = body.length
    if (n < 2) return { ciara: '', plocha: '', strop: null as number | null }
    const najvyssia = Math.max(...body, 1)
    // strop ukázať, len keď je blízko rýchlosti (inak by graf splaskol)
    const ukazStrop = strop != null && strop > 0 && strop <= najvyssia * 1.5
    const max = ukazStrop ? Math.max(najvyssia, strop!) : najvyssia
    const y = (v: number) => H - 2 - (v / max) * (H - 4)
    const pts = body.map((v, i) => [(i / (n - 1)) * W, y(v)])
    const ciara = pts.map(([x, yy], i) => `${i ? 'L' : 'M'}${x.toFixed(1)} ${yy.toFixed(1)}`).join('')
    return { ciara, plocha: `${ciara}L${W} ${H}L0 ${H}Z`, strop: ukazStrop ? y(strop!) : null }
  })
</script>

<svg viewBox="0 0 {W} {H}" preserveAspectRatio="none" aria-hidden="true">
  <path d={cesty.plocha} class="plocha" />
  <path d={cesty.ciara} class="ciara" />
  {#if cesty.strop != null}
    <line x1="0" x2={W} y1={cesty.strop} y2={cesty.strop} class="strop" />
  {/if}
</svg>

<style>
  svg {
    display: block;
    width: 100%;
    height: 34px;
  }
  .plocha {
    fill: color-mix(in oklch, var(--accent) 16%, transparent);
  }
  .ciara {
    fill: none;
    stroke: var(--accent);
    stroke-width: 1.5;
    vector-effect: non-scaling-stroke;
    stroke-linejoin: round;
  }
  .strop {
    stroke: var(--muted);
    stroke-width: 1;
    stroke-dasharray: 3 3;
    vector-effect: non-scaling-stroke;
  }
</style>
