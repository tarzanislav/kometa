// Formáty a kvalita zvuku – spoločné pre karty Konverzia zvuku a Hudobné CD.

export type IdFormatu = 'mp3' | 'aac' | 'opus' | 'vorbis' | 'wma' | 'flac' | 'alac' | 'wav'

export const FORMATY: { id: IdFormatu; nazov: string; format: string; popis: string; koder?: 'mp3' | 'opus' | 'vorbis' }[] = [
  { id: 'mp3', nazov: 'MP3', format: 'prehrá všetko', popis: 'Autorádio, starý prehrávač, telefón – MP3 prehrá každé zariadenie.', koder: 'mp3' },
  { id: 'aac', nazov: 'AAC', format: 'M4A', popis: 'Lepší zvuk ako MP3 pri rovnakej veľkosti. iPhone, Android, väčšina áut.' },
  { id: 'opus', nazov: 'Opus', format: 'najúspornejší', popis: 'Najlepší zvuk v malom súbore. Telefóny, VLC, foobar2000 – staré prehrávače nie.', koder: 'opus' },
  { id: 'vorbis', nazov: 'Ogg Vorbis', format: 'OGG', popis: 'Voľný formát s dobrým zvukom – Android, hry, VLC.', koder: 'vorbis' },
  { id: 'wma', nazov: 'WMA', format: 'Windows Media', popis: 'Pre staršie zariadenia, ktoré chcú WMA. Inak radšej MP3 alebo AAC.' },
  { id: 'flac', nazov: 'FLAC', format: 'bezstratovo', popis: 'Presná kópia zvuku asi v polovičnej veľkosti oproti WAV – na archív a dobré prehrávače.' },
  { id: 'alac', nazov: 'ALAC', format: 'bezstratovo · M4A', popis: 'Bezstratový formát Apple – iPhone, iTunes a Hudba v Macu.' },
  { id: 'wav', nazov: 'WAV', format: 'nekomprimovaný', popis: 'Surový zvuk pre strihové programy a napaľovanie CD. Veľký súbor.' },
]
export const MP3_KVALITY = [
  { id: 'v0', text: 'VBR V0 – ≈ 245 kb/s, najvyššia' },
  { id: 'v1', text: 'VBR V1 – ≈ 225 kb/s' },
  { id: 'v2', text: 'VBR V2 – ≈ 190 kb/s (odporúčané)' },
  { id: 'v3', text: 'VBR V3 – ≈ 175 kb/s' },
  { id: 'v4', text: 'VBR V4 – ≈ 165 kb/s' },
  { id: 'v5', text: 'VBR V5 – ≈ 130 kb/s' },
  { id: 'v6', text: 'VBR V6 – ≈ 115 kb/s' },
  { id: 'v7', text: 'VBR V7 – ≈ 100 kb/s' },
  { id: 'v8', text: 'VBR V8 – ≈ 85 kb/s' },
  { id: 'v9', text: 'VBR V9 – ≈ 65 kb/s, najmenší súbor' },
  { id: 'c320', text: 'CBR 320 kb/s – stála rýchlosť' },
  { id: 'c256', text: 'CBR 256 kb/s' },
  { id: 'c192', text: 'CBR 192 kb/s' },
  { id: 'c160', text: 'CBR 160 kb/s' },
  { id: 'c128', text: 'CBR 128 kb/s' },
]
export const VYSVETLENIE: Record<IdFormatu, string> = {
  mp3: 'VBR mení rýchlosť podľa hudby – zložitá pasáž dostane viac, tichá menej, takže pri rovnakej veľkosti znie lepšie. V2 je pre väčšinu ľudí na nerozoznanie od CD, V0 je istota pre náročných. Stálu rýchlosť (CBR) zvoľ len pre zariadenie, ktoré VBR nezvládne.',
  aac: 'Kodér AAC z FFmpeg so stálou rýchlosťou. 256 kb/s je na nerozoznanie od originálu, 192 kb/s stačí na bežné počúvanie.',
  opus: 'Opus pri 128 kb/s znie ako originál, 96 kb/s stačí do slúchadiel a 64 kb/s na hovorené slovo. Zvuk sa vždy prevzorkuje na 48 kHz – tak Opus pracuje.',
  vorbis: 'Kvalita q6 (≈ 192 kb/s) je na nerozoznanie od originálu, q4 (≈ 128 kb/s) stačí na bežné počúvanie.',
  wma: 'WMA so stálou rýchlosťou; 192 kb/s je dobrá kvalita. Najviac dva kanály – priestorový zvuk sa zmieša do sterea.',
  flac: 'Úroveň mení len veľkosť súboru a rýchlosť kódovania – zvuk je vždy bitovo rovnaký ako originál. 8 dá najmenší súbor, 0 je najrýchlejšia.',
  alac: 'Bezstratovo – zvuk je bitovo rovnaký ako originál. Bitová hĺbka je v rozšírených voľbách.',
  wav: '16 bitov je kvalita CD, 24 bitov sa hodí na strih a ďalšie úpravy. Pri znížení z 24 na 16 bitov sa pridá jemný šum (dithering), aby sa nestratili najtichšie detaily.',
}
export const CIELE = [
  { id: '-14', text: '−14 LUFS – ako Spotify a YouTube' },
  { id: '-16', text: '−16 LUFS – mobil, auto, Apple Music (odporúčané)' },
  { id: '-18', text: '−18 LUFS – ako ReplayGain' },
  { id: '-23', text: '−23 LUFS – vysielanie EBU R128, veľká dynamika' },
  { id: 'vlastna', text: 'Vlastná' },
]
