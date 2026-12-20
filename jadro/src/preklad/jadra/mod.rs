//! Výpočtové jadrá prekladača – aritmetika modelu Marian presne ako v IRIS 0.6.2
//! (`Numerics/Kernels.cs`, `RowKernels.cs`, `Matrix.cs`), aby preklad vyšiel na bit rovnako.
//!
//! IRIS má dve aritmetiky podľa procesora a Kometa obe:
//! - **A** (IRIS s AVX2 + FMA, bežné vydanie pre x64): husté vrstvy majú na každý výstup jeden
//!   akumulátor s 8 dráhami a FMA, dráhy sa sčítajú v poradí ((0+1)+(2+3))+((4+5)+(6+7)), zvyšok
//!   riadku po jednom bez FMA, nakoniec `súčet·mierka + bias` bez FMA; skalárny súčin v pozornosti
//!   (`Dot`) má 8 dráh bez FMA; e^x log-softmaxu spája násobenie a sčítanie.
//! - **B** (IRIS -compat, x64 bez AVX2): 4 dráhy bez FMA, riadok int8 sa najprv rozšíri na float.
//!
//! Cesty ([`Cesta`]): A cez AVX2 + FMA (`avx2`, x86-64 s detekciou za behu), A cez NEON (`neon`,
//! ARM64 – tá istá aritmetika 2 × 4 dráhy s `vfmaq_f32`), A bez intrinsík (referencia – pole dráh
//! a `mul_add`, na bit rovnaká, na skúšky a núdzu) a B v čistom Ruste (záloha pre x64 bez AVX2).
//! Premenná `KOMETA_PREKLAD_JADRA=a|b|ref` cestu vynúti. Rust násobenie a sčítanie nespája sám,
//! `mul_add` je len tam, kde má IRIS FMA. Váhy int8 sa na float rozširujú v registri (žiadna
//! celočíselná aritmetika). Každý výstup hustej vrstvy sa počíta rovnako sám aj v dávke, takže
//! riadok dáva ten istý výsledok pri jednej vete, v lúči aj v dávke viet.
//!
//! Softmax pozornosti a zvyšok log-softmaxu volajú `expf` knižnice libm (ako IRIS cez `MathF.Exp`),
//! LayerNorm sčíta v double, pozície počíta v double cez `sin`, `cos`, `pow`.

mod exp;

#[cfg(target_arch = "x86_64")]
mod avx2;
#[cfg(target_arch = "aarch64")]
mod neon;

use std::sync::OnceLock;

use super::matica::{Matica, Vahy};

pub(crate) use exp::{exp_a, exp_b};

/// Premenná prostredia, ktorá vynúti cestu jadier: `a` (vektorová A), `b`, `ref` (A bez intrinsík).
pub const PREMENNA: &str = "KOMETA_PREKLAD_JADRA";

/// Aritmetika výpočtu (pozri modul).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Aritmetika {
    /// IRIS s AVX2 + FMA
    A,
    /// IRIS -compat (bez AVX2)
    B,
}

/// Ktorý kód počíta.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Cesta {
    /// A cez AVX2 + FMA (x86-64)
    Avx2,
    /// A cez NEON (ARM64)
    Neon,
    /// A bez intrinsík (pole dráh a `mul_add`)
    Referencia,
    /// B: 4 dráhy bez FMA
    B,
}

impl Cesta {
    /// Cesta pre tento procesor: A cez AVX2 + FMA alebo NEON, inak B; premenná
    /// [`PREMENNA`] ju môže vynútiť. Zistí sa raz za beh programu.
    pub fn predvolena() -> Cesta {
        static CESTA: OnceLock<Cesta> = OnceLock::new();
        *CESTA.get_or_init(|| {
            let vynutena = std::env::var(PREMENNA).ok();
            match vynutena.as_deref().map(str::trim) {
                Some("b" | "B") => Cesta::B,
                Some("ref" | "REF") => Cesta::Referencia,
                Some("a" | "A") => Cesta::vektorova_a().unwrap_or(Cesta::Referencia),
                _ => Cesta::vektorova_a().unwrap_or(Cesta::B),
            }
        })
    }

    /// Vektorová cesta aritmetiky A, ak ju procesor má.
    pub fn vektorova_a() -> Option<Cesta> {
        #[cfg(target_arch = "x86_64")]
        {
            (is_x86_feature_detected!("avx2") && is_x86_feature_detected!("fma"))
                .then_some(Cesta::Avx2)
        }
        #[cfg(target_arch = "aarch64")]
        {
            Some(Cesta::Neon)
        }
        #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
        {
            None
        }
    }

    /// Cesty, ktoré na tomto procesore bežia (na skúšky).
    pub fn dostupne() -> Vec<Cesta> {
        let mut cesty: Vec<Cesta> = Cesta::vektorova_a().into_iter().collect();
        cesty.extend([Cesta::Referencia, Cesta::B]);
        cesty
    }

    pub fn aritmetika(self) -> Aritmetika {
        match self {
            Cesta::B => Aritmetika::B,
            _ => Aritmetika::A,
        }
    }

    /// Meno cesty („AVX2 + FMA“, „NEON“, „referencia“, „B“).
    pub fn nazov(self) -> &'static str {
        match self {
            Cesta::Avx2 => "AVX2 + FMA",
            Cesta::Neon => "NEON",
            Cesta::Referencia => "referencia",
            Cesta::B => "B (bez FMA)",
        }
    }

    /// Cesta, ktorá naozaj pobeží: vektorová, ktorú procesor nemá, nahradí referencia.
    fn skutocna(self) -> Cesta {
        match self {
            Cesta::Avx2 | Cesta::Neon if Cesta::vektorova_a() != Some(self) => Cesta::Referencia,
            ine => ine,
        }
    }
}

/// Váha hustej vrstvy (float32 alebo int8) a jej rozšírenie na float – po jednej a po ôsmich do
/// registra vektorovej cesty.
pub(crate) trait Vaha: Copy + Send + Sync {
    fn f(self) -> f32;
    #[cfg(target_arch = "x86_64")]
    unsafe fn nacitaj_avx(p: *const Self) -> std::arch::x86_64::__m256;
    #[cfg(target_arch = "aarch64")]
    unsafe fn nacitaj_neon(
        p: *const Self,
    ) -> (
        std::arch::aarch64::float32x4_t,
        std::arch::aarch64::float32x4_t,
    );
}

impl Vaha for f32 {
    #[inline(always)]
    fn f(self) -> f32 {
        self
    }
    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    unsafe fn nacitaj_avx(p: *const f32) -> std::arch::x86_64::__m256 {
        avx2::nacitaj_f32(p)
    }
    #[cfg(target_arch = "aarch64")]
    #[inline(always)]
    unsafe fn nacitaj_neon(
        p: *const f32,
    ) -> (
        std::arch::aarch64::float32x4_t,
        std::arch::aarch64::float32x4_t,
    ) {
        neon::nacitaj_f32(p)
    }
}

impl Vaha for i8 {
    #[inline(always)]
    fn f(self) -> f32 {
        f32::from(self)
    }
    #[cfg(target_arch = "x86_64")]
    #[inline(always)]
    unsafe fn nacitaj_avx(p: *const i8) -> std::arch::x86_64::__m256 {
        avx2::nacitaj_i8(p)
    }
    #[cfg(target_arch = "aarch64")]
    #[inline(always)]
    unsafe fn nacitaj_neon(
        p: *const i8,
    ) -> (
        std::arch::aarch64::float32x4_t,
        std::arch::aarch64::float32x4_t,
    ) {
        neon::nacitaj_i8(p)
    }
}

/// Súčet ôsmich dráh v poradí .NET (`Vector256.Sum`): ((0+1)+(2+3))+((4+5)+(6+7)).
#[inline(always)]
pub(crate) fn sucet8(e: [f32; 8]) -> f32 {
    ((e[0] + e[1]) + (e[2] + e[3])) + ((e[4] + e[5]) + (e[6] + e[7]))
}

/// Súčet štyroch dráh v poradí .NET (`Vector128.Sum`): (0+1)+(2+3).
#[inline(always)]
fn sucet4(e: [f32; 4]) -> f32 {
    (e[0] + e[1]) + (e[2] + e[3])
}

/// y[t, o] = (x[t] · W[o]) × mierka[o] + b[o] pre všetkých `n` riadkov x; W je `[výstupy, vstupy]`
/// (ako v PyTorch), x má `n × vstupy` hodnôt, y `n × výstupy`.
pub fn linear(cesta: Cesta, x: &[f32], n: usize, w: &Matica, bias: Option<&[f32]>, y: &mut [f32]) {
    let (vstupy, vystupy) = (w.stlpce(), w.riadky());
    assert!(
        x.len() >= n * vstupy && y.len() >= n * vystupy && bias.is_none_or(|b| b.len() >= vystupy),
        "hustá vrstva: rozmery nesedia (n {n}, vstupy {vstupy}, výstupy {vystupy})"
    );
    let v = Vrstva {
        vstupy,
        vystupy,
        bias,
    };
    match w.vahy() {
        Vahy::F32(hodnoty) => linear_s(cesta, x, n, hodnoty, None, &v, y),
        Vahy::I8 { hodnoty, mierky } => linear_s(cesta, x, n, hodnoty, Some(mierky), &v, y),
    }
}

/// Rozmery a bias hustej vrstvy.
pub(crate) struct Vrstva<'a> {
    pub vstupy: usize,
    pub vystupy: usize,
    pub bias: Option<&'a [f32]>,
}

impl Vrstva<'_> {
    #[inline(always)]
    pub fn posun(&self, o: usize) -> f32 {
        self.bias.map_or(0.0, |b| b[o])
    }
}

#[inline(always)]
pub(crate) fn mierka(mierky: Option<&[f32]>, o: usize) -> f32 {
    mierky.map_or(1.0, |m| m[o])
}

fn linear_s<V: Vaha>(
    cesta: Cesta,
    x: &[f32],
    n: usize,
    w: &[V],
    mierky: Option<&[f32]>,
    v: &Vrstva,
    y: &mut [f32],
) {
    assert!(w.len() >= v.vstupy * v.vystupy);
    match cesta.skutocna() {
        #[cfg(target_arch = "x86_64")]
        // SAFETY: cesta Avx2 len pri zistenom AVX2 a FMA (`skutocna`); rozmery overené vyššie
        Cesta::Avx2 => unsafe { avx2::linear(x, n, w, mierky, v, y) },
        #[cfg(target_arch = "aarch64")]
        // SAFETY: NEON má každý procesor ARM64; rozmery overené vyššie
        Cesta::Neon => unsafe { neon::linear(x, n, w, mierky, v, y) },
        Cesta::B => linear_b(x, n, w, mierky, v, y),
        _ => linear_ref(x, n, w, mierky, v, y),
    }
}

/// A bez intrinsík: každý výstup jeden akumulátor s 8 dráhami a FMA.
fn linear_ref<V: Vaha>(
    x: &[f32],
    n: usize,
    w: &[V],
    mierky: Option<&[f32]>,
    v: &Vrstva,
    y: &mut [f32],
) {
    for o in 0..v.vystupy {
        let riadok = &w[o * v.vstupy..(o + 1) * v.vstupy];
        let (m, b) = (mierka(mierky, o), v.posun(o));
        for t in 0..n {
            let s = sucin_fma8(&x[t * v.vstupy..(t + 1) * v.vstupy], riadok);
            y[t * v.vystupy + o] = s * m + b;
        }
    }
}

/// Σ x·w: 8 dráh s FMA, súčet dráh v poradí .NET, zvyšok po jednom bez FMA.
#[inline(always)]
fn sucin_fma8<V: Vaha>(x: &[f32], w: &[V]) -> f32 {
    let (xs, _) = x.as_chunks::<8>();
    let cele = xs.len() * 8;
    let mut acc = [0f32; 8];
    for (xc, wc) in xs.iter().zip(w[..cele].as_chunks::<8>().0) {
        for l in 0..8 {
            acc[l] = xc[l].mul_add(wc[l].f(), acc[l]);
        }
    }
    let mut s = sucet8(acc);
    for (a, b) in x[cele..].iter().zip(&w[cele..]) {
        s += a * b.f();
    }
    s
}

/// B: riadok int8 sa rozšíri na float, potom `Dot` so 4 dráhami bez FMA; float32 bez mierky.
fn linear_b<V: Vaha>(
    x: &[f32],
    n: usize,
    w: &[V],
    mierky: Option<&[f32]>,
    v: &Vrstva,
    y: &mut [f32],
) {
    let mut riadok = vec![0f32; v.vstupy];
    for o in 0..v.vystupy {
        for (r, h) in riadok.iter_mut().zip(&w[o * v.vstupy..(o + 1) * v.vstupy]) {
            *r = h.f();
        }
        let b = v.posun(o);
        for t in 0..n {
            let s = sucin_b(&x[t * v.vstupy..(t + 1) * v.vstupy], &riadok);
            // IRIS: float32 `Dot + bias`, int8 `Dot × mierka + bias`
            y[t * v.vystupy + o] = match mierky {
                Some(m) => s * m[o] + b,
                None => s + b,
            };
        }
    }
}

/// `Kernels.Dot` – skalárny súčin bez FMA (pozornosť): A 8 dráh, B 4 dráhy.
pub fn dot(cesta: Cesta, a: &[f32], b: &[f32]) -> f32 {
    let b = &b[..a.len()];
    match cesta.skutocna() {
        #[cfg(target_arch = "x86_64")]
        // SAFETY: cesta Avx2 len pri zistenom AVX2 (`skutocna`); dĺžky rovnaké
        Cesta::Avx2 => unsafe { avx2::dot(a, b) },
        #[cfg(target_arch = "aarch64")]
        // SAFETY: NEON má každý procesor ARM64; dĺžky rovnaké
        Cesta::Neon => unsafe { neon::dot(a, b) },
        Cesta::B => sucin_b(a, b),
        _ => sucin8(a, b),
    }
}

/// A: 8 dráh bez FMA.
#[inline(always)]
fn sucin8(a: &[f32], b: &[f32]) -> f32 {
    let (asx, _) = a.as_chunks::<8>();
    let cele = asx.len() * 8;
    let mut acc = [0f32; 8];
    for (ac, bc) in asx.iter().zip(b[..cele].as_chunks::<8>().0) {
        for l in 0..8 {
            acc[l] += ac[l] * bc[l];
        }
    }
    let mut s = sucet8(acc);
    for (x, y) in a[cele..].iter().zip(&b[cele..]) {
        s += x * y;
    }
    s
}

/// B: 4 dráhy bez FMA.
#[inline(always)]
fn sucin_b(a: &[f32], b: &[f32]) -> f32 {
    let (asx, _) = a.as_chunks::<4>();
    let cele = asx.len() * 4;
    let mut acc = [0f32; 4];
    for (ac, bc) in asx.iter().zip(b[..cele].as_chunks::<4>().0) {
        for l in 0..4 {
            acc[l] += ac[l] * bc[l];
        }
    }
    let mut s = sucet4(acc);
    for (x, y) in a[cele..].iter().zip(&b[cele..]) {
        s += x * y;
    }
    s
}

/// `Math.Max` / `MathF.Max` v .NET: NaN vyhráva, +0 je väčšia než −0 (výsledok nezávisí od poradia).
#[inline(always)]
pub(crate) fn max_net(a: f32, b: f32) -> f32 {
    if a.is_nan() {
        a
    } else if b.is_nan() {
        b
    } else if a > b {
        a
    } else if b > a || a.is_sign_negative() {
        b
    } else {
        a
    }
}

fn maximum(row: &[f32]) -> f32 {
    row.iter().fold(f32::NEG_INFINITY, |m, &v| max_net(m, v))
}

/// Σ exp(x − max): po ôsmich e^x ako `Vector256.Exp` v .NET do dvoch štvoríc double, zvyšok `expf`.
#[inline(always)]
fn sucet_exp_s(row: &[f32], max: f32, exp: impl Fn(f32) -> f32) -> f64 {
    let (osmice, zvysok) = row.as_chunks::<8>();
    let mut acc = [0f64; 8];
    for c in osmice {
        for k in 0..8 {
            acc[k] += f64::from(exp(c[k] - max));
        }
    }
    let t = [
        acc[0] + acc[4],
        acc[1] + acc[5],
        acc[2] + acc[6],
        acc[3] + acc[7],
    ];
    let mut sum = (t[0] + t[1]) + (t[2] + t[3]);
    for &v in zvysok {
        sum += f64::from((v - max).exp());
    }
    sum
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx2,fma")]
unsafe fn sucet_exp_fma(row: &[f32], max: f32) -> f64 {
    sucet_exp_s(row, max, exp_a)
}

fn sucet_exp(cesta: Cesta, row: &[f32], max: f32) -> f64 {
    match cesta.skutocna() {
        #[cfg(target_arch = "x86_64")]
        // SAFETY: cesta Avx2 len pri zistenom AVX2 a FMA
        Cesta::Avx2 => unsafe { sucet_exp_fma(row, max) },
        Cesta::B => sucet_exp_s(row, max, exp_b),
        _ => sucet_exp_s(row, max, exp_a),
    }
}

/// Log-softmax riadku na mieste; súčet exponenciál v double (`Kernels.LogSoftmax`).
pub fn log_softmax(cesta: Cesta, row: &mut [f32]) {
    let max = maximum(row);
    let log = sucet_exp(cesta, row, max).ln() as f32;
    for v in row.iter_mut() {
        *v = *v - max - log;
    }
}

/// log Σ exp(x), súčet v double (`Kernels.LogSumExp`).
pub fn log_sum_exp(cesta: Cesta, row: &[f32]) -> f64 {
    let max = maximum(row);
    if max == f32::NEG_INFINITY {
        return f64::NEG_INFINITY;
    }
    f64::from(max) + sucet_exp(cesta, row, max).ln()
}

/// Softmax riadku na mieste (pozornosť): `expf`, súčet vo float po poradí.
pub fn softmax(row: &mut [f32]) {
    let max = maximum(row);
    let mut sum = 0f32;
    for v in row.iter_mut() {
        *v = (*v - max).exp();
        sum += *v;
    }
    for v in row.iter_mut() {
        *v /= sum;
    }
}

/// LayerNorm každého z `n` riadkov na mieste: priemer a rozptyl v double, potom
/// `(x − m) · mierka · zisk + bias` vo float.
pub fn layer_norm(x: &mut [f32], n: usize, sirka: usize, zisk: &[f32], bias: &[f32], eps: f32) {
    for row in x[..n * sirka].chunks_exact_mut(sirka) {
        let mut sum = 0f64;
        for &v in row.iter() {
            sum += f64::from(v);
        }
        let mean = sum / sirka as f64;
        let mut stvorce = 0f64;
        for &v in row.iter() {
            let d = f64::from(v) - mean;
            stvorce += d * d;
        }
        let m = mean as f32;
        let mierka = (1.0 / (stvorce / sirka as f64 + f64::from(eps)).sqrt()) as f32;
        for ((v, &g), &b) in row.iter_mut().zip(zisk).zip(bias) {
            *v = (*v - m) * mierka * g + b;
        }
    }
}

/// a += b po prvkoch.
pub fn pripocitaj(a: &mut [f32], b: &[f32]) {
    for (x, y) in a.iter_mut().zip(b) {
        *x += y;
    }
}

/// y += a · x po prvkoch (bez FMA).
pub fn pripocitaj_nasobok(y: &mut [f32], x: &[f32], a: f32) {
    for (v, w) in y.iter_mut().zip(x) {
        *v += a * w;
    }
}

/// SiLU („swish“): x · σ(x) na mieste, ako IRIS `x / (1 + e^−x)`.
pub fn silu(x: &mut [f32]) {
    for v in x {
        *v /= 1.0 + (-*v).exp();
    }
}

/// ReLU: max(0, x) na mieste (`MathF.Max`).
pub fn relu(x: &mut [f32]) {
    for v in x {
        *v = max_net(0.0, *v);
    }
}

/// Index najväčšej hodnoty; pri rovnosti prvý (ako argmax v PyTorch).
pub fn argmax(x: &[f32]) -> usize {
    let mut najlepsi = 0;
    for i in 1..x.len() {
        if x[i] > x[najlepsi] {
            najlepsi = i;
        }
    }
    najlepsi
}

/// Sínusové pozície Marianu: sin(pos / 10000^(2k/dim)) v prvej polovici vektora, cos tých istých
/// uhlov v druhej; v double, zaokrúhlené na float (ako IRIS a referencia).
pub fn pozicie(pocet: usize, dim: usize) -> Vec<f32> {
    let mut t = vec![0f32; pocet * dim];
    let siny = dim.div_ceil(2);
    let uhol = |p: f64, k: usize| p / 10000f64.powf(2.0 * k as f64 / dim as f64);
    for (pos, riadok) in t.chunks_exact_mut(dim).enumerate() {
        let p = pos as f64;
        let (sinusy, kosinusy) = riadok.split_at_mut(siny);
        for (k, v) in sinusy.iter_mut().enumerate() {
            *v = uhol(p, k).sin() as f32;
        }
        for (k, v) in kosinusy.iter_mut().enumerate() {
            *v = uhol(p, k).cos() as f32;
        }
    }
    t
}
