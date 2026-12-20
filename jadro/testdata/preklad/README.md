# Skúšobné dáta prekladača (`jadro/src/preklad`)

Prekladač v Komete je prepis prekladača [IRIS](https://github.com/tarzanislav/iris) 0.6.2 z C# do
Rustu. Tieto súbory overujú, že prepis dáva **presne to isté ako IRIS** (`cargo test` v `jadro/`,
skúšky `preklad::skusky`). Všetko je malé (spolu pod 1 MB); skutočné modely (~235 MB) v repozitári
nie sú.

| súbor | čo je v ňom | odkiaľ |
|---|---|---|
| `tokenizer/nfkc.model`, `bytes.model`, `user.model` | malé modely SentencePiece unigram (pravidlá NFKC; bajtová záloha; dva používateľské kúsky `<film>`, `IRIS`) natrénované na vymyslenom texte | skúšobné dáta IRIS 0.6.2 (`tests/Iris.Tests/testdata/tokenizer`), vyrobené knižnicou SentencePiece skriptom `tools/reference/make_tokenizer_testdata.py` v IRIS |
| `tokenizer/expected.json` | kúsky, id a dekódovanie skutočného SentencePiece pre 167 textov × 3 modely | tamže |
| `mala-int8.iris` | náhodný model Marian: int8 (mierka na riadok), relu, značka cieľa `>>slk<<` (+ `>>pol<<` len v slovníku), renormalize; d_model 44, ffn 76, 4 hlavy, kóder 2 vrstvy, dekodér 1 | generátor |
| `mala-f32.iris` | náhodný model Marian: float32, swish, bez značky, bez škálovania vektorov, `</s>` a `<unk>` uprostred slovníka, dekodér 2 hlavy a ffn 60 | generátor |
| `modely.json` | čo IRIS z malých modelov prečíta: konfigurácia, tenzory (meno, typ, tvar, poloha, SHA-256 hodnôt), bloby, riadky matíc po vynásobení mierkou | generátor |
| `konfig.json` | 40 nastavení (dobré aj poškodené) a ako ich IRIS prečíta alebo odmietne | generátor |
| `marian.json` | tokenizér Marian: id zdroja, id cieľa, dekódovanie (malé modely a tokenizér NFKC so značkou aj bez nej) | generátor |
| `vety.json` | delenie viet (skratky, ruské skratky, „>>“ titulkov, úvodzovky, konce riadkov, zriedkavé znaky) | generátor |
| `znaky.json` | triedy znakov UTF-16 v .NET (`char.IsWhiteSpace`, `IsUpper`, `IsLetter`, `IsDigit`) a porovnanie bez veľkosti písmen | generátor |
| `preklady.json` | preklady malých modelov v IRIS (greedy a lúč, skóre, logity prvého kroku, text s príliš dlhou vetou) | generátor |
| `jadra-a.json` | výpočtové jadrá IRIS na pevných vstupoch (husté vrstvy float32 a int8, `Dot`, LayerNorm, softmax, log-softmax, e^x, SiLU, ReLU, pozície) a malé modely (logity, kľúče kódera, greedy a lúč) v **aritmetike A** – IRIS s AVX2 + FMA | generátor (príkaz `jadra`) |
| `jadra-b.json` | to isté v **aritmetike B** – IRIS s `DOTNET_EnableAVX2=0` (4 dráhy, bez FMA, ako IRIS -compat) | generátor (príkaz `jadra`) |
| `skutocne.json` | **ručná skúška:** tokenizácia a údaje troch skutočných modelov z vydania IRIS 0.6.2 | generátor (príkaz `skutocne`) |

Malé modely a zlaté súbory vyrobil kód IRIS 0.6.2 (licencia Apache-2.0, autor dovolil použitie
v Komete pod MIT); obsah je vymyslený alebo náhodný. Súbory `.iris` a `.model` sú v
`.gitattributes` ako binárne.

## Znova vyrobiť (len ručne, v CI sa nestavia)

Potrebuje .NET SDK 10 a klon IRIS na značke `v0.6.2` (IRIS nemá balíky NuGet, zostaví sa bez internetu):

```sh
git clone https://github.com/tarzanislav/iris ../iris && git -C ../iris checkout v0.6.2
cd jadro/testdata/preklad/generator
dotnet build -c Release -p:IrisZdroj=/cesta/k/iris
G=bin/Release/net10.0/Iris.Tests
$G zlate ..                              # malé modely a *.json (výsledok je vždy rovnaký)
$G znaky ../../../src/preklad/znaky.rs   # tabuľky písmen a číslic pre delenie viet
$G skutocne /priečinok/s/modelmi ../skutocne.json
$G jadra .. ../jadra-a.json                          # na procesore s AVX2 + FMA
DOTNET_EnableAVX2=0 $G jadra .. ../jadra-b.json      # aritmetika B (príkaz overí, ktorá beží)
```

Vstupy jadier vyrába celočíselný generátor (LCG) – tie isté čísla počíta skúška v Ruste
(`preklad::skusky_i2`), takže v JSON sú len výsledky. Čo nezávisí od knižnice libm, sa porovnáva na
bit na každom systéme; softmax, log-softmax, pozície a logity (volajú `expf`, `log`, `sin`, `cos`,
`pow`) na bit na Linuxe x64, inde s toleranciou 1e-5 – tokeny sa musia zhodovať všade.

Ručná skúška so skutočnými modelmi (`opus-mt-tc-big-zle-zlw-ru-cs-int8.iris`,
`multislav-bidi-ces-slk-cs-sk-int8.iris`, `opus-mt-tc-big-zle-en-ru-en-int8.iris` z
[vydania IRIS 0.6.2](https://github.com/tarzanislav/iris/releases/tag/v0.6.2), licencia CC BY 4.0):

```sh
KOMETA_MODELY_IRIS=/priečinok/s/modelmi cargo test --release -p kometa-jadro skutocne_modely -- --ignored
```

Zhoda celých prekladov s IRIS na skutočných modeloch (120 vymyslených ruských viet RU→CS, RU→SK,
RU→EN, greedy aj lúč) beží vo workflow `.github/workflows/preklad-zhoda.yml` (ručne alebo pri zmene
`jadro/src/preklad`); lokálne:

```sh
python3 tests/preklad_zhoda.py stiahni --ciel /tmp/zhoda --iris iris-0.6.2-linux-x64.tar.gz
cargo build --release -p kometa-jadro
python3 tests/preklad_zhoda.py porovnaj --iris /tmp/zhoda/iris/iris --kometa target/release/kometa --modely /tmp/zhoda/modely
```

Cestu výpočtových jadier vynúti premenná `KOMETA_PREKLAD_JADRA=a|b|ref` (A cez AVX2/NEON, B, A
bez intrinsík).
