//! Windows: napaľovanie cez IMAPI2 – súčasť Windows (COM), bez ďalších programov.
//!
//! - napaľovačky: `IDiscMaster2` + `IDiscRecorder2` (písmeno mechaniky → cesta `\\.\D:`, rovnaká
//!   ako v karte Hudobné CD);
//! - disk: `IDiscFormat2Data` (druh, prázdny, voľné sektory), inak `IDiscFormat2Erase`;
//! - dáta: `IDiscFormat2Data::Write` z obrazu ISO, disk sa uzavrie, overenie
//!   `IBurnVerification` (úplné – porovná napísané s obrazom);
//! - zvukové CD: `IRawCDImageCreator` + `IDiscFormat2RawCD` (Disc-At-Once, 2 s medzery alebo bez
//!   medzier); mechanika bez zápisu RAW → `IDiscFormat2TrackAtOnce` (vždy 2 s medzery);
//! - mazanie: `IDiscFormat2Erase`;
//! - priebeh: udalosti `DDiscFormat2*Events` (IMAPI2 ich volá cez `IDispatch::Invoke`), zrušenie
//!   `CancelWrite` priamo v udalosti;
//! - počas napaľovania sa vypne AutoPlay (`DisableMcn`) a uspávanie (`SetThreadExecutionState`).

use super::{
    InfoNapalovacky, Medium, Priebeh, PripraveneCd, VolbyZapisu, Zapisovac, BEZ_DISKU, ZRUSENE,
};
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;
use windows::core::{implement, Interface, Ref, BSTR, GUID, HSTRING};
use windows::Win32::Foundation::{E_NOTIMPL, VARIANT_BOOL, VARIANT_FALSE, VARIANT_TRUE};
use windows::Win32::Storage::Imapi::*;
use windows::Win32::System::Com::{
    CoCreateInstance, CoInitializeEx, CoUninitialize, IConnectionPoint, IConnectionPointContainer,
    IDispatch, IDispatch_Impl, IStream, ITypeInfo, CLSCTX_ALL, COINIT_MULTITHREADED,
    DISPATCH_FLAGS, DISPPARAMS, EXCEPINFO, SAFEARRAY, STGM_READ, STGM_SHARE_DENY_WRITE,
};
use windows::Win32::System::Ole::{
    SafeArrayDestroy, SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound,
};
use windows::Win32::System::Power::{SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED};
use windows::Win32::System::Variant::{VariantClear, VARIANT, VT_BSTR, VT_DISPATCH, VT_I4};
use windows::Win32::UI::Shell::SHCreateStreamOnFileEx;

pub struct Imapi;

/// Zapne alebo vypne zákaz uspania počítača (pre vlákno, ktoré napaľuje).
pub fn nespat(zapnut: bool) {
    unsafe {
        if zapnut {
            SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
        } else {
            SetThreadExecutionState(ES_CONTINUOUS);
        }
    }
}

/// COM v tomto vlákne (MTA); pri skončení sa uvoľní.
struct Com(bool);

impl Com {
    fn new() -> Com {
        let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        Com(hr.is_ok())
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

fn vytvor<T: Interface>(clsid: &GUID) -> windows::core::Result<T> {
    unsafe { CoCreateInstance(clsid, None, CLSCTX_ALL) }
}

fn ano(b: bool) -> VARIANT_BOOL {
    if b {
        VARIANT_TRUE
    } else {
        VARIANT_FALSE
    }
}

fn klient() -> BSTR {
    BSTR::from("Kometa")
}

// ---------------------------------------------------------------------------------------------
// Chyby
// ---------------------------------------------------------------------------------------------

/// Chyba IMAPI2 → veta pre človeka.
fn popis(e: &windows::core::Error) -> String {
    let kod = e.code().0 as u32;
    match kod {
        0xC0AA_0002 => ZRUSENE.into(),
        0xC0AA_0202 => BEZ_DISKU.into(),
        0xC0AA_0203 => {
            "Na tento disk sa napaľovať nedá – vlož CD-R, CD-RW, DVD±R alebo DVD±RW.".into()
        }
        0xC0AA_0204 => "Disk je vložený naopak – otoč ho popisom nahor.".into(),
        0xC0AA_0205 | 0xC0AA_0207 => "Disk sa ešte načítava – o chvíľu to skús znova.".into(),
        0xC0AA_0209 => "Disk je chránený proti zápisu.".into(),
        0xC0AA_0210 => {
            "Napaľovačku práve používa iný program (napríklad iný napaľovací program alebo \
                        napaľovanie v Prieskumníkovi) – zatvor ho a skús to znova."
                .into()
        }
        0xC0AA_0300 => {
            "Zápis sa prerušil – počítač nestíhal posielať údaje (prerušené napaľovanie \
                        disk CD-R či DVD-R zvyčajne znehodnotí). Skús nižšiu rýchlosť."
                .into()
        }
        0xC0AA_0301 => "Napaľovačka odpovedala nečakane – disk je asi chybný, skús iný.".into(),
        0xC0AA_0404 => "Obraz sa na disk nezmestí.".into(),
        0xC0AA_0405 | 0xC0AA_0506 | 0xC0AA_0606 => {
            "Disk nie je prázdny – vlož prázdny disk alebo prepisovateľný najprv vymaž.".into()
        }
        _ => {
            let m = e.message();
            let m = m.trim();
            if m.is_empty() {
                format!("Napaľovanie sa nepodarilo (chyba 0x{kod:08X}).")
            } else {
                format!("Napaľovanie sa nepodarilo: {m} (0x{kod:08X})")
            }
        }
    }
}

/// Disk sa po vložení či vymazaní chvíľu načítava – volanie sa zopakuje (najviac ~40 s).
fn kym_nacita<T>(mut f: impl FnMut() -> windows::core::Result<T>) -> windows::core::Result<T> {
    let mut pokus = 0;
    loop {
        match f() {
            Err(e)
                if matches!(e.code().0 as u32, 0xC0AA_0205 | 0xC0AA_0207) && pokus < 20 =>
            {
                pokus += 1;
                std::thread::sleep(std::time::Duration::from_secs(2));
            }
            r => return r,
        }
    }
}

trait Ludsky<T> {
    fn ludsky(self) -> Result<T, String>;
}

impl<T> Ludsky<T> for windows::core::Result<T> {
    fn ludsky(self) -> Result<T, String> {
        self.map_err(|e| popis(&e))
    }
}

// ---------------------------------------------------------------------------------------------
// SAFEARRAY a VARIANT
// ---------------------------------------------------------------------------------------------

enum Hodnota {
    Cislo(i32),
    Text(String),
    Ine,
}

/// Prečíta (a uvoľní) jednorozmerné pole VARIANT.
unsafe fn pole(sa: *mut SAFEARRAY) -> Vec<Hodnota> {
    let mut out = vec![];
    if sa.is_null() {
        return out;
    }
    unsafe {
        let (Ok(od), Ok(po)) = (SafeArrayGetLBound(sa, 1), SafeArrayGetUBound(sa, 1)) else {
            let _ = SafeArrayDestroy(sa);
            return out;
        };
        for i in od..=po {
            let mut v = VARIANT::default();
            if SafeArrayGetElement(sa, &i, &mut v as *mut VARIANT as *mut core::ffi::c_void).is_ok()
            {
                let vt = v.Anonymous.Anonymous.vt;
                out.push(if vt == VT_I4 {
                    Hodnota::Cislo(v.Anonymous.Anonymous.Anonymous.lVal)
                } else if vt == VT_BSTR {
                    Hodnota::Text((*v.Anonymous.Anonymous.Anonymous.bstrVal).to_string())
                } else {
                    Hodnota::Ine
                });
                let _ = VariantClear(&mut v);
            }
        }
        let _ = SafeArrayDestroy(sa);
    }
    out
}

unsafe fn dispatch(v: &VARIANT) -> Option<IDispatch> {
    unsafe {
        if v.Anonymous.Anonymous.vt == VT_DISPATCH {
            (*v.Anonymous.Anonymous.Anonymous.pdispVal).clone()
        } else {
            None
        }
    }
}

unsafe fn cislo(v: &VARIANT) -> i32 {
    unsafe {
        if v.Anonymous.Anonymous.vt == VT_I4 {
            v.Anonymous.Anonymous.Anonymous.lVal
        } else {
            0
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Udalosti (priebeh)
// ---------------------------------------------------------------------------------------------

#[implement(
    DDiscFormat2DataEvents,
    DDiscFormat2EraseEvents,
    DDiscFormat2RawCDEvents,
    DDiscFormat2TrackAtOnceEvents
)]
struct Udalosti {
    p: Priebeh,
    /// sektorov za sekundu pri rýchlosti 1× (CD 75, DVD 676)
    za_1x: f64,
    /// skladieb pri zápise po skladbách
    skladieb: i32,
    posledne: Mutex<Option<(Instant, i32, Option<f64>)>>,
}

impl Udalosti {
    fn new(p: &Priebeh, cd: bool, skladieb: usize) -> Udalosti {
        Udalosti {
            p: p.klon(),
            za_1x: if cd { 75.0 } else { 676.0 },
            skladieb: skladieb.max(1) as i32,
            posledne: Mutex::new(None),
        }
    }

    fn rychlost(&self, lba: i32) -> Option<f64> {
        let mut p = self.posledne.lock().unwrap();
        match *p {
            Some((t, _, r)) if t.elapsed().as_secs_f64() < 1.5 => r,
            Some((t, l, _)) => {
                let s = t.elapsed().as_secs_f64();
                let r = ((lba - l).max(0) as f64 / s / self.za_1x).max(0.0);
                let r = (r > 0.1).then_some((r * 10.0).round() / 10.0);
                *p = Some((Instant::now(), lba, r));
                r
            }
            None => {
                *p = Some((Instant::now(), lba, None));
                None
            }
        }
    }

    fn spracuj(
        &self,
        object: Option<&IDispatch>,
        progress: Option<&IDispatch>,
        mazanie: Option<(i32, i32)>,
    ) {
        if self.p.zrusene() {
            if let Some(o) = object {
                unsafe {
                    if let Ok(d) = o.cast::<IDiscFormat2Data>() {
                        let _ = d.CancelWrite();
                    } else if let Ok(r) = o.cast::<IDiscFormat2RawCD>() {
                        let _ = r.CancelWrite();
                    } else if let Ok(t) = o.cast::<IDiscFormat2TrackAtOnce>() {
                        let _ = t.CancelAddTrack();
                    }
                }
            }
            return;
        }
        if let Some((uplynulo, spolu)) = mazanie {
            self.p
                .faza("maze", uplynulo as f64 / spolu.max(1) as f64, None);
            return;
        }
        let Some(pr) = progress else { return };
        unsafe {
            if let Ok(a) = pr.cast::<IDiscFormat2DataEventArgs>() {
                match a.CurrentAction().map(|x| x.0).unwrap_or(-1) {
                    4 => {
                        let (s, n, w) = (
                            a.StartLba().unwrap_or(0),
                            a.SectorCount().unwrap_or(0),
                            a.LastWrittenLba().unwrap_or(0),
                        );
                        let r = self.rychlost(w);
                        self.p.faza("napaluje", (w - s) as f64 / n.max(1) as f64, r);
                    }
                    5 => self.p.faza("uzatvara", 0.5, None),
                    7 => {
                        let (u, z) = (a.ElapsedTime().unwrap_or(0), a.RemainingTime().unwrap_or(0));
                        self.p
                            .faza("overuje", u as f64 / (u + z).max(1) as f64, None);
                    }
                    _ => self.p.faza("napaluje", 0.0, None),
                }
            } else if let Ok(a) = pr.cast::<IDiscFormat2RawCDEventArgs>() {
                match a.CurrentAction().map(|x| x.0).unwrap_or(-1) {
                    2 => {
                        let (s, n, w) = (
                            a.StartLba().unwrap_or(0),
                            a.SectorCount().unwrap_or(0),
                            a.LastWrittenLba().unwrap_or(0),
                        );
                        let podiel = if n > 0 {
                            (w - s) as f64 / n as f64
                        } else {
                            let (u, z) =
                                (a.ElapsedTime().unwrap_or(0), a.RemainingTime().unwrap_or(0));
                            u as f64 / (u + z).max(1) as f64
                        };
                        self.p.faza("napaluje", podiel, self.rychlost(w));
                    }
                    3 => self.p.faza("uzatvara", 0.5, None),
                    _ => self.p.faza("napaluje", 0.0, None),
                }
            } else if let Ok(a) = pr.cast::<IDiscFormat2TrackAtOnceEventArgs>() {
                let skladba = a.CurrentTrackNumber().unwrap_or(1).max(1);
                match a.CurrentAction().map(|x| x.0).unwrap_or(-1) {
                    2 => {
                        let (s, n, w) = (
                            a.StartLba().unwrap_or(0),
                            a.SectorCount().unwrap_or(0),
                            a.LastWrittenLba().unwrap_or(0),
                        );
                        let v_skladbe = (w - s) as f64 / n.max(1) as f64;
                        let podiel = ((skladba - 1) as f64 + v_skladbe.clamp(0.0, 1.0))
                            / self.skladieb as f64;
                        self.p.faza("napaluje", podiel, self.rychlost(w));
                    }
                    3 => self.p.faza("uzatvara", 0.5, None),
                    _ => {}
                }
            }
        }
    }
}

impl IDispatch_Impl for Udalosti_Impl {
    fn GetTypeInfoCount(&self) -> windows::core::Result<u32> {
        Ok(0)
    }

    fn GetTypeInfo(&self, _itinfo: u32, _lcid: u32) -> windows::core::Result<ITypeInfo> {
        Err(E_NOTIMPL.into())
    }

    fn GetIDsOfNames(
        &self,
        _riid: *const GUID,
        _rgsznames: *const windows::core::PCWSTR,
        _cnames: u32,
        _lcid: u32,
        _rgdispid: *mut i32,
    ) -> windows::core::Result<()> {
        Err(E_NOTIMPL.into())
    }

    fn Invoke(
        &self,
        dispidmember: i32,
        _riid: *const GUID,
        _lcid: u32,
        _wflags: DISPATCH_FLAGS,
        pdispparams: *const DISPPARAMS,
        _pvarresult: *mut VARIANT,
        _pexcepinfo: *mut EXCEPINFO,
        _puargerr: *mut u32,
    ) -> windows::core::Result<()> {
        if dispidmember != 0x200 || pdispparams.is_null() {
            return Ok(());
        }
        unsafe {
            let p = &*pdispparams;
            if p.rgvarg.is_null() {
                return Ok(());
            }
            // argumenty sú v opačnom poradí
            let a = std::slice::from_raw_parts(p.rgvarg, p.cArgs as usize);
            match a.len() {
                2 => {
                    let (o, pr) = (dispatch(&a[1]), dispatch(&a[0]));
                    self.spracuj(o.as_ref(), pr.as_ref(), None);
                }
                3 => {
                    let o = dispatch(&a[2]);
                    self.spracuj(o.as_ref(), None, Some((cislo(&a[1]), cislo(&a[0]))));
                }
                _ => {}
            }
        }
        Ok(())
    }
}

impl DDiscFormat2DataEvents_Impl for Udalosti_Impl {
    fn Update(
        &self,
        object: Ref<IDispatch>,
        progress: Ref<IDispatch>,
    ) -> windows::core::Result<()> {
        self.spracuj(object.as_ref(), progress.as_ref(), None);
        Ok(())
    }
}

impl DDiscFormat2RawCDEvents_Impl for Udalosti_Impl {
    fn Update(
        &self,
        object: Ref<IDispatch>,
        progress: Ref<IDispatch>,
    ) -> windows::core::Result<()> {
        self.spracuj(object.as_ref(), progress.as_ref(), None);
        Ok(())
    }
}

impl DDiscFormat2TrackAtOnceEvents_Impl for Udalosti_Impl {
    fn Update(
        &self,
        object: Ref<IDispatch>,
        progress: Ref<IDispatch>,
    ) -> windows::core::Result<()> {
        self.spracuj(object.as_ref(), progress.as_ref(), None);
        Ok(())
    }
}

impl DDiscFormat2EraseEvents_Impl for Udalosti_Impl {
    fn Update(
        &self,
        object: Ref<IDispatch>,
        elapsedseconds: i32,
        estimatedtotalseconds: i32,
    ) -> windows::core::Result<()> {
        self.spracuj(
            object.as_ref(),
            None,
            Some((elapsedseconds, estimatedtotalseconds)),
        );
        Ok(())
    }
}

/// Pripojenie udalostí k objektu IMAPI2; pri zániku sa odpojí.
struct Pripojenie(IConnectionPoint, u32);

impl Pripojenie {
    fn new<T: Interface>(
        zdroj: &T,
        iid: &GUID,
        sink: &windows::core::IUnknown,
    ) -> windows::core::Result<Pripojenie> {
        unsafe {
            let c: IConnectionPointContainer = zdroj.cast()?;
            let cp = c.FindConnectionPoint(iid)?;
            let k = cp.Advise(sink)?;
            Ok(Pripojenie(cp, k))
        }
    }
}

impl Drop for Pripojenie {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.Unadvise(self.1);
        }
    }
}

fn sink(p: &Priebeh, cd: bool, skladieb: usize) -> windows::core::Result<windows::core::IUnknown> {
    let d: DDiscFormat2DataEvents = Udalosti::new(p, cd, skladieb).into();
    d.cast()
}

// ---------------------------------------------------------------------------------------------
// Mechaniky a disk
// ---------------------------------------------------------------------------------------------

struct Napalovacka {
    rec: IDiscRecorder2,
    cesta: String,
    nazov: String,
}

fn napalovacky() -> windows::core::Result<Vec<Napalovacka>> {
    let master: IDiscMaster2 = vytvor(&MsftDiscMaster2)?;
    let mut out = vec![];
    unsafe {
        if master
            .IsSupportedEnvironment()
            .map(|x| x.0 == 0)
            .unwrap_or(true)
        {
            return Ok(out);
        }
        for i in 0..master.Count()? {
            let Ok(id) = master.get_Item(i) else { continue };
            let rec: IDiscRecorder2 = vytvor(&MsftDiscRecorder2)?;
            if rec.InitializeDiscRecorder(&id).is_err() {
                continue;
            }
            let pismeno = pole(rec.VolumePathNames().unwrap_or(std::ptr::null_mut()))
                .into_iter()
                .find_map(|h| match h {
                    Hodnota::Text(t) => Some(t.trim_end_matches('\\').to_string()),
                    _ => None,
                });
            let vyrobca = rec.VendorId().map(|x| x.to_string()).unwrap_or_default();
            let model = rec.ProductId().map(|x| x.to_string()).unwrap_or_default();
            let meno = format!("{} {}", vyrobca.trim(), model.trim())
                .trim()
                .to_string();
            let (cesta, nazov) = match &pismeno {
                Some(p) => (
                    format!(r"\\.\{p}"),
                    format!("{p} {meno}").trim().to_string(),
                ),
                None => (format!("imapi:{id}"), meno),
            };
            out.push(Napalovacka { rec, cesta, nazov });
        }
    }
    Ok(out)
}

fn najdi(cesta: &str) -> Result<IDiscRecorder2, String> {
    napalovacky()
        .ludsky()?
        .into_iter()
        .find(|n| n.cesta.eq_ignore_ascii_case(cesta))
        .map(|n| n.rec)
        .ok_or_else(|| "Napaľovačka sa nenašla – je pripojená?".to_string())
}

fn druh(t: IMAPI_MEDIA_PHYSICAL_TYPE) -> (&'static str, bool) {
    match t {
        IMAPI_MEDIA_TYPE_CDROM => ("CD-ROM", false),
        IMAPI_MEDIA_TYPE_CDR => ("CD-R", true),
        IMAPI_MEDIA_TYPE_CDRW => ("CD-RW", true),
        IMAPI_MEDIA_TYPE_DVDROM => ("DVD-ROM", false),
        IMAPI_MEDIA_TYPE_DVDRAM => ("DVD-RAM", true),
        IMAPI_MEDIA_TYPE_DVDPLUSR => ("DVD+R", true),
        IMAPI_MEDIA_TYPE_DVDPLUSRW => ("DVD+RW", true),
        IMAPI_MEDIA_TYPE_DVDPLUSR_DUALLAYER => ("DVD+R DL", true),
        IMAPI_MEDIA_TYPE_DVDDASHR => ("DVD-R", true),
        IMAPI_MEDIA_TYPE_DVDDASHRW => ("DVD-RW", true),
        IMAPI_MEDIA_TYPE_DVDDASHR_DUALLAYER => ("DVD-R DL", true),
        IMAPI_MEDIA_TYPE_DVDPLUSRW_DUALLAYER => ("DVD+RW DL", true),
        IMAPI_MEDIA_TYPE_BDROM => ("BD-ROM", false),
        IMAPI_MEDIA_TYPE_BDR => ("BD-R", true),
        IMAPI_MEDIA_TYPE_BDRE => ("BD-RE", true),
        _ => ("", false),
    }
}

fn medium(rec: &IDiscRecorder2) -> Medium {
    unsafe {
        let Ok(data) = vytvor::<IDiscFormat2Data>(&MsftDiscFormat2Data) else {
            return Medium::chyba("IMAPI2 vo Windows nefunguje (služba napaľovania je vypnutá?).");
        };
        if !data
            .IsRecorderSupported(rec)
            .map(|x| x.0 != 0)
            .unwrap_or(false)
        {
            return Medium {
                stav: "nepodporovany".into(),
                text: "Táto mechanika disky len číta – napaľovať nevie.".into(),
                ..Default::default()
            };
        }
        let podporovany = data.IsCurrentMediaSupported(rec).map(|x| x.0 != 0);
        if !matches!(podporovany, Ok(true)) {
            // disk, na ktorý sa dáta zapísať nedajú: prázdna mechanika, lisované CD, uzavretý disk
            if let Ok(e) = vytvor::<IDiscFormat2Erase>(&MsftDiscFormat2Erase) {
                if e.SetRecorder(rec).is_ok() {
                    match e.CurrentPhysicalMediaType() {
                        Ok(t) if t != IMAPI_MEDIA_TYPE_UNKNOWN => {
                            let (d, zapisovatelny) = druh(t);
                            return Medium {
                                stav: if zapisovatelny {
                                    "data"
                                } else {
                                    "nepodporovany"
                                }
                                .into(),
                                druh: d.into(),
                                ..Default::default()
                            }
                            .dopln();
                        }
                        Err(x) if x.code().0 as u32 == 0xC0AA_0202 => return Medium::bez_disku(),
                        _ => {}
                    }
                }
            }
            return match podporovany {
                Err(x) if x.code().0 as u32 == 0xC0AA_0202 => Medium::bez_disku(),
                Err(x) => Medium::chyba(popis(&x)),
                _ => Medium::bez_disku(),
            };
        }
        if let Err(e) = data.SetRecorder(rec) {
            return Medium::chyba(popis(&e));
        }
        let (d, _) = druh(
            data.CurrentPhysicalMediaType()
                .unwrap_or(IMAPI_MEDIA_TYPE_UNKNOWN),
        );
        let stav = data.CurrentMediaStatus().map(|x| x.0).unwrap_or(0);
        let prazdny = stav & IMAPI_FORMAT2_DATA_MEDIA_STATE_BLANK.0 != 0
            || data
                .MediaHeuristicallyBlank()
                .map(|x| x.0 != 0)
                .unwrap_or(false);
        let celkom = data.TotalSectorsOnMedia().unwrap_or(0).max(0) as u64;
        let volne = data.FreeSectorsOnMedia().unwrap_or(0).max(0) as u64;
        Medium {
            stav: if prazdny { "prazdny" } else { "data" }.into(),
            druh: d.into(),
            kapacita: celkom,
            volne: if prazdny { volne.max(celkom) } else { volne },
            ..Default::default()
        }
        .dopln()
    }
}

fn prud(subor: &Path) -> Result<IStream, String> {
    unsafe {
        SHCreateStreamOnFileEx(
            &HSTRING::from(subor.as_os_str()),
            STGM_READ.0 | STGM_SHARE_DENY_WRITE.0,
            0,
            false,
            None,
        )
    }
    .map_err(|e| format!("Súbor {} sa nedá otvoriť: {}", subor.display(), e.message()))
}

/// Rýchlosť zápisu v sektoroch za sekundu (−1 = najvyššia).
fn rychlost(cd: bool, v: &VolbyZapisu) -> i32 {
    match (v.pomaly, cd) {
        (false, _) => -1,
        (true, true) => 16 * 75,
        (true, false) => 4 * 676,
    }
}

/// Vypne AutoPlay počas zápisu a zapne ho po ňom.
struct BezAutoplay<'a>(&'a IDiscRecorder2);

impl<'a> BezAutoplay<'a> {
    fn new(r: &'a IDiscRecorder2) -> Self {
        unsafe {
            let _ = r.DisableMcn();
        }
        BezAutoplay(r)
    }
}

impl Drop for BezAutoplay<'_> {
    fn drop(&mut self) {
        unsafe {
            let _ = self.0.EnableMcn();
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Zapisovač
// ---------------------------------------------------------------------------------------------

impl Zapisovac for Imapi {
    fn mechaniky(&self) -> Result<Vec<InfoNapalovacky>, String> {
        let _com = Com::new();
        Ok(napalovacky()
            .ludsky()?
            .into_iter()
            .map(|n| InfoNapalovacky {
                medium: medium(&n.rec),
                cesta: n.cesta,
                nazov: n.nazov,
            })
            .filter(|n| n.medium.text != "Táto mechanika disky len číta – napaľovať nevie.")
            .collect())
    }

    fn napal_obraz(
        &self,
        cesta: &str,
        obraz: &Path,
        v: &VolbyZapisu,
        p: &Priebeh,
    ) -> Result<(), String> {
        let _com = Com::new();
        let rec = najdi(cesta)?;
        let cd = medium(&rec).cd;
        let stream = prud(obraz)?;
        unsafe {
            let data: IDiscFormat2Data = vytvor(&MsftDiscFormat2Data).ludsky()?;
            data.SetRecorder(&rec).ludsky()?;
            data.SetClientName(&klient()).ludsky()?;
            data.SetForceMediaToBeClosed(VARIANT_TRUE).ludsky()?;
            let _ = data.SetWriteSpeed(rychlost(cd, v), VARIANT_FALSE);
            if let Ok(ver) = data.cast::<IBurnVerification>() {
                let _ = ver.SetBurnVerificationLevel(if v.overit {
                    IMAPI_BURN_VERIFICATION_FULL
                } else {
                    IMAPI_BURN_VERIFICATION_NONE
                });
            }
            let s = sink(p, cd, 1).ludsky()?;
            let _u = Pripojenie::new(&data, &DDiscFormat2DataEvents::IID, &s).ludsky()?;
            let _a = BezAutoplay::new(&rec);
            kym_nacita(|| data.Write(&stream)).map_err(|e| {
                if p.zrusene() {
                    ZRUSENE.to_string()
                } else {
                    popis(&e)
                }
            })?;
        }
        if v.overit {
            p.faza("overuje", 1.0, None);
        }
        Ok(())
    }

    fn napal_zvuk(
        &self,
        cesta: &str,
        cd: &PripraveneCd,
        _docasny: &Path,
        v: &VolbyZapisu,
        p: &Priebeh,
    ) -> Result<(), String> {
        let _com = Com::new();
        let rec = najdi(cesta)?;
        let zrus = |e: windows::core::Error| {
            if p.zrusene() {
                ZRUSENE.to_string()
            } else {
                popis(&e)
            }
        };
        unsafe {
            let raw: IDiscFormat2RawCD = vytvor(&MsftDiscFormat2RawCD).ludsky()?;
            let typ = if raw
                .IsRecorderSupported(&rec)
                .map(|x| x.0 != 0)
                .unwrap_or(false)
                && raw
                    .IsCurrentMediaSupported(&rec)
                    .map(|x| x.0 != 0)
                    .unwrap_or(false)
                && raw.SetRecorder(&rec).is_ok()
            {
                let typy: Vec<i32> =
                    pole(raw.SupportedSectorTypes().unwrap_or(std::ptr::null_mut()))
                        .into_iter()
                        .filter_map(|h| match h {
                            Hodnota::Cislo(c) => Some(c),
                            _ => None,
                        })
                        .collect();
                [
                    IMAPI_FORMAT2_RAW_CD_SUBCODE_PQ_ONLY,
                    IMAPI_FORMAT2_RAW_CD_SUBCODE_IS_RAW,
                    IMAPI_FORMAT2_RAW_CD_SUBCODE_IS_COOKED,
                ]
                .into_iter()
                .find(|t| typy.contains(&t.0))
            } else {
                None
            };
            let s = sink(p, true, cd.stopy.len()).ludsky()?;
            let _a = BezAutoplay::new(&rec);
            match typ {
                Some(typ) => {
                    // Disc-At-Once: celé CD naraz, medzery podľa voľby
                    raw.SetClientName(&klient()).ludsky()?;
                    raw.SetRequestedSectorType(typ).ludsky()?;
                    let obraz: IRawCDImageCreator = vytvor(&MsftRawCDImageCreator).ludsky()?;
                    obraz.SetResultingImageType(typ).ludsky()?;
                    // VARIANT_FALSE = bežné 2 s medzery, VARIANT_TRUE = bez medzier
                    obraz.SetDisableGaplessAudio(ano(!cd.medzery)).ludsky()?;
                    for st in &cd.stopy {
                        obraz
                            .AddTrack(IMAPI_CD_SECTOR_AUDIO, &prud(&st.pcm)?)
                            .ludsky()?;
                    }
                    let prud_cd = obraz.CreateResultImage().ludsky()?;
                    let _ = raw.SetWriteSpeed(rychlost(true, v), VARIANT_FALSE);
                    let _u = Pripojenie::new(&raw, &DDiscFormat2RawCDEvents::IID, &s).ludsky()?;
                    kym_nacita(|| raw.PrepareMedia()).map_err(&zrus)?;
                    let r = raw.WriteMedia(&prud_cd).map_err(&zrus);
                    let _ = raw.ReleaseMedia();
                    r?;
                }
                None => {
                    // mechanika nevie zápis RAW – po skladbách (vždy s 2 s medzerami)
                    let tao: IDiscFormat2TrackAtOnce =
                        vytvor(&MsftDiscFormat2TrackAtOnce).ludsky()?;
                    tao.SetRecorder(&rec).ludsky()?;
                    tao.SetClientName(&klient()).ludsky()?;
                    let _ = tao.SetWriteSpeed(rychlost(true, v), VARIANT_FALSE);
                    let _u =
                        Pripojenie::new(&tao, &DDiscFormat2TrackAtOnceEvents::IID, &s).ludsky()?;
                    kym_nacita(|| tao.PrepareMedia()).map_err(&zrus)?;
                    let mut r = Ok(());
                    for st in &cd.stopy {
                        if p.zrusene() {
                            r = Err(ZRUSENE.to_string());
                            break;
                        }
                        if let Err(e) =
                            prud(&st.pcm).and_then(|x| tao.AddAudioTrack(&x).map_err(&zrus))
                        {
                            r = Err(e);
                            break;
                        }
                    }
                    p.faza("uzatvara", 0.5, None);
                    let _ = tao.ReleaseMedia();
                    r?;
                }
            }
        }
        Ok(())
    }

    fn vymaz(&self, cesta: &str, uplne: bool, p: &Priebeh) -> Result<(), String> {
        let _com = Com::new();
        let rec = najdi(cesta)?;
        unsafe {
            let e: IDiscFormat2Erase = vytvor(&MsftDiscFormat2Erase).ludsky()?;
            e.SetRecorder(&rec).ludsky()?;
            e.SetClientName(&klient()).ludsky()?;
            e.SetFullErase(ano(uplne)).ludsky()?;
            let s = sink(p, true, 1).ludsky()?;
            let _u = Pripojenie::new(&e, &DDiscFormat2EraseEvents::IID, &s).ludsky()?;
            let _a = BezAutoplay::new(&rec);
            kym_nacita(|| e.EraseMedia()).ludsky()?;
        }
        p.faza("maze", 1.0, None);
        Ok(())
    }

    fn vysun(&self, cesta: &str) -> bool {
        let _com = Com::new();
        match najdi(cesta) {
            Ok(r) => unsafe { r.EjectMedia().is_ok() },
            Err(_) => super::super::cd::vysun(cesta),
        }
    }
}

#[cfg(test)]
mod skusky {
    use super::*;

    /// IMAPI2 sa dá použiť (v CI bez napaľovačky aspoň zoznam a obraz zvukového CD bez mechaniky).
    #[test]
    fn imapi2_bez_mechaniky() {
        let _com = Com::new();
        match napalovacky() {
            Ok(n) => eprintln!("napaľovačiek: {}", n.len()),
            Err(e) => eprintln!("IMAPI2 nie je k dispozícii: {}", popis(&e)),
        }
        let d = std::env::temp_dir().join(format!("kometa-imapi-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let pcm = d.join("01.pcm");
        std::fs::write(&pcm, vec![0u8; 2352 * 300]).unwrap();
        unsafe {
            let Ok(obraz) = vytvor::<IRawCDImageCreator>(&MsftRawCDImageCreator) else {
                eprintln!("IRawCDImageCreator nie je – preskakujem");
                return;
            };
            obraz
                .SetResultingImageType(IMAPI_FORMAT2_RAW_CD_SUBCODE_PQ_ONLY)
                .unwrap();
            obraz.SetDisableGaplessAudio(VARIANT_FALSE).unwrap();
            for _ in 0..2 {
                obraz
                    .AddTrack(IMAPI_CD_SECTOR_AUDIO, &prud(&pcm).unwrap())
                    .unwrap();
            }
            assert_eq!(obraz.NumberOfExistingTracks().unwrap(), 2);
            assert!(obraz.CreateResultImage().is_ok());
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn udalosti_sa_daju_pripojit_ako_com() {
        let _com = Com::new();
        let p = Priebeh::new(Default::default(), |_, _, _| {});
        let s = sink(&p, true, 1).unwrap();
        assert!(s.cast::<DDiscFormat2EraseEvents>().is_ok());
        assert!(s.cast::<DDiscFormat2RawCDEvents>().is_ok());
        assert!(s.cast::<IDispatch>().is_ok());
    }
}
