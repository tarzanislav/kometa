// Spoločné pre jazykové stopy: karta Jazyky aj výber pre celý playlist či kanál – názvy, poradie, vkladanie.

import { app } from './app.svelte'

export type Zvuk = 'oboje' | 'aac' | 'opus'

export const ZVUKY: { id: Zvuk; text: string }[] = [
  { id: 'oboje', text: 'AAC + Opus' },
  { id: 'aac', text: 'Len AAC' },
  { id: 'opus', text: 'Len Opus' },
]

export const KVALITY = ['Najlepšia', '2160p', '1440p', '1080p', '720p', '480p']

// Jazyky a ich názvy sú v registri jazykov jadra (jadro/src/jazyk.rs) – okno ich dostane v `init`.

/** Poradie jazykov: CZ, SK, EN, PL, HU, RU – ostatné za nimi. */
export function prioritaJazykov(): string[] {
  return app.init?.jazyky_priorita ?? []
}

/** Jazyky, v ktorých YouTube najčastejšie dabuje (a naše): [kód, názov]. */
export function bezneJazyky(): [string, string][] {
  return app.init?.jazyky_bezne ?? []
}

export function nazovJazyka(kod: string): string {
  return bezneJazyky().find(([k]) => k.toLowerCase() === kod.toLowerCase())?.[1] ?? kod.toUpperCase()
}

/** Predvolené poradie jazykov názvov videí z YouTube (za nimi pôvodný názov). */
export function nazvyPredvolene(): string[] {
  return app.init?.nazvy_predvolene ?? []
}

/** Krátky popis poradia názvov, napr. „CZ → SK → EN → originál“. */
export function popisNazvov(poradie: string[] | undefined): string {
  const p = poradie ?? nazvyPredvolene()
  if (!p.length) return 'vždy pôvodný názov'
  return [...p.map((k) => (k === 'cs' ? 'CZ' : k.toUpperCase())), 'originál'].join(' → ')
}

export function priorita(kod: string): number {
  const i = prioritaJazykov().indexOf(kod.toLowerCase().split('-')[0])
  return i < 0 ? Infinity : i
}

/** Vloží jazyk na jeho miesto: CZ, SK, EN, PL, HU, RU podľa poradia, ostatné na koniec. */
export function vlozJazyk(poradie: string[], kod: string): string[] {
  if (poradie.includes(kod)) return poradie
  const p = priorita(kod)
  const j = p === Infinity ? -1 : poradie.findIndex((k) => priorita(k) > p)
  return j < 0 ? [...poradie, kod] : [...poradie.slice(0, j), kod, ...poradie.slice(j)]
}

/** Voľby jazykov pre položky frontu – rovnaké kľúče ako jadro. */
export interface VolbyJazykov {
  poradie: string[]
  original: boolean
  zvuk: Zvuk
  zvuky: Record<string, Zvuk>
  kontajner: 'mkv' | 'mp4'
  kvalita: string
  rezim: 'video' | 'audio'
  bez_jazykov: 'povodny' | 'preskocit'
  /** ku každému jazyku zvuku aj titulky v tom istom jazyku */
  titulky?: 'vypnute' | 'jazyky' | 'vybrane'
  /** aj automatické titulky YouTube, keď autor nedal vlastné */
  titulky_auto?: boolean
  /** režim „vybrane“: jazyky titulkov (len cs, sk, en) a či aj originál */
  titulky_jazyky?: string[]
  titulky_original?: boolean
  /** titulky aj ako .srt vedľa videa */
  titulky_srt?: boolean
  /** zdroj titulkov aj strojový preklad IRIS (offline) */
  titulky_iris?: boolean
}

/** Výsledok zistenia jazykov vo viacerých videách (jazyky_zistit). */
export interface ZisteneVideo {
  url: string
  nazov?: string
  /** pôvodný názov a jazyk zvoleného názvu („“ = pôvodný) */
  povodny?: string
  jazyk_nazvu?: string
  nazvy?: import('./typy').NazvyVidea | null
  dlzka?: number | null
  nahlad?: string
  /** základné kódy jazykov zvuku, napr. ["cs", "en", "ru"] */
  jazyky?: string[]
  original?: string | null
  chyba?: string
}

export interface ZisteneJazyky {
  preskumanych: number
  videa: ZisteneVideo[]
  jazyky: { kod: string; nazov: string; pocet: number; original: number }[]
}

/** Vzorka na zistenie jazykov: najviac `max` videí rovnomerne z celého výberu. */
export function vzorka<T>(zoznam: T[], max = 10): T[] {
  if (zoznam.length <= max) return zoznam
  return Array.from({ length: max }, (_, i) => zoznam[Math.floor((i * zoznam.length) / max)])
}
