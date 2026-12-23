//! Bezpečné nahradenie súboru človeka novou verziou: dočasný súbor vedľa → hotový a overený →
//! premenovanie. Nový súbor prevezme práva, časy a ďalšie vlastnosti pôvodného; odkaz (symlink)
//! ostane odkazom – nahradí sa súbor, na ktorý ukazuje. Súbor len na čítanie sa neprepisuje.
//!
//! O každom rozpracovanom súbore je záznam v `~/.kometa/preklad/rozpracovane/`. Keď sa Kometa preruší,
//! po štarte podľa neho uprace zvyšok ([`uprac_po_starte`]) – cudzie priečinky sa nikdy
//! neprehľadávajú. Keby na disku pôvodný súbor chýbal (FAT nahradenie nerobí naraz), hotový
//! a overený nový súbor sa dá na jeho miesto; nikdy sa nemaže.

use super::evidencia::{sync_priecinok, zapis_json_trvalo};
use crate::chyba::{Chyba, Vysledok};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs::{File, Metadata, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Duration;

/// Začiatok mena dočasných súborov vedľa videa.
const PREDPONA: &str = ".kometa-titulky-";

fn priecinok() -> PathBuf {
    crate::sluzba::nastavenia::priecinok_nastaveni()
        .join("preklad")
        .join("rozpracovane")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Zaznam {
    docasny: PathBuf,
    ciel: PathBuf,
    /// veľkosť hotového a overeného dočasného súboru (0 = ešte nie je hotový)
    overeny: u64,
}

/// Súbor, na ktorý cesta ukazuje (odkaz sa rozviaže, inak tá istá cesta).
pub fn skutocny(cesta: &Path) -> io::Result<PathBuf> {
    if std::fs::symlink_metadata(cesta)?.is_symlink() {
        std::fs::canonicalize(cesta)
    } else {
        Ok(cesta.to_path_buf())
    }
}

/// Je súbor chránený proti zápisu (príznak len na čítanie, práva, `chattr +i`)? Taký sa neprepisuje,
/// hoci by ho premenovanie nahradilo.
pub fn len_na_citanie(cesta: &Path) -> bool {
    std::fs::metadata(cesta).is_ok_and(|m| m.permissions().readonly())
        || OpenOptions::new()
            .write(true)
            .open(cesta)
            .is_err_and(|e| e.kind() == io::ErrorKind::PermissionDenied)
}

/// Zámok nad prepisovaním súborov – dve spustené Komety (okno a príkaz) nerobia naraz. Uvoľní sa
/// zahodením (aj pádom programu). `None` = disk zámky nepozná.
pub fn zamkni(zrus: &dyn Fn() -> bool) -> Vysledok<Option<File>> {
    let d = priecinok();
    let _ = std::fs::create_dir_all(&d);
    zamkni_v(&d, zrus)
}

fn zamkni_v(d: &Path, zrus: &dyn Fn() -> bool) -> Vysledok<Option<File>> {
    let Ok(f) = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(d.join("zamok"))
    else {
        return Ok(None);
    };
    loop {
        match f.try_lock() {
            Ok(()) => return Ok(Some(f)),
            Err(std::fs::TryLockError::WouldBlock) => {
                if zrus() {
                    return Err(Chyba::Pauza);
                }
                std::thread::sleep(Duration::from_millis(100));
            }
            Err(std::fs::TryLockError::Error(_)) => return Ok(None),
        }
    }
}

/// Rozpracovaná nová verzia súboru `ciel`. Zahodením sa dočasný súbor aj záznam zmažú.
pub struct Praca {
    ciel: PathBuf,
    docasny: PathBuf,
    zaznam: PathBuf,
}

impl Praca {
    /// Založí prázdny dočasný súbor vedľa `ciel` (jedinečné meno, nič sa neprepíše).
    pub fn zacni(ciel: &Path) -> Vysledok<Self> {
        Self::zacni_v(&priecinok(), ciel)
    }

    fn zacni_v(d: &Path, ciel: &Path) -> Vysledok<Self> {
        let id = format!(
            "{}-{:x}",
            crate::sluzba::fronta::nove_id(),
            std::process::id()
        );
        let pripona = ciel
            .extension()
            .map(|e| e.to_string_lossy().into_owned())
            .unwrap_or_else(|| "mkv".into());
        let p = Praca {
            ciel: ciel.to_path_buf(),
            docasny: ciel.with_file_name(format!("{PREDPONA}{id}.{pripona}")),
            zaznam: d.join(format!("{id}.json")),
        };
        // bez záznamu (napr. cesta, ktorá nie je text) by sa len po výpadku zvyšok neupratal
        let _ = p.zapis(0);
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&p.docasny)?;
        Ok(p)
    }

    fn zapis(&self, overeny: u64) -> io::Result<()> {
        zapis_json_trvalo(
            &self.zaznam,
            &Zaznam {
                docasny: self.docasny.clone(),
                ciel: self.ciel.clone(),
                overeny,
            },
        )
    }

    pub fn docasny(&self) -> &Path {
        &self.docasny
    }

    /// Nahradí cieľ hotovým a overeným dočasným súborom. `vlastnosti` = údaje pôvodného súboru
    /// spred čítania.
    pub fn nahrad(self, vlastnosti: &Metadata) -> Vysledok<()> {
        prenes_vlastnosti(vlastnosti, &self.ciel, &self.docasny);
        let f = OpenOptions::new().read(true).open(&self.docasny)?;
        // vo Windows sa na disk zapisuje len cez súbor otvorený na zápis – ten už je zapísaný
        let _ = f.sync_all();
        let velkost = f.metadata()?.len();
        drop(f);
        let _ = self.zapis(velkost.max(1));
        premenuj(&self.docasny, &self.ciel)?;
        zaznamenaj_zmenu(&self.ciel);
        Ok(())
    }
}

impl Drop for Praca {
    fn drop(&mut self) {
        // pôvodný súbor chýba (nahradenie na FAT sa prerušilo): nový je jediný – ostane aj so záznamom
        if std::fs::symlink_metadata(&self.ciel).is_err() && self.docasny.exists() {
            return;
        }
        let _ = std::fs::remove_file(&self.docasny);
        let _ = std::fs::remove_file(&self.zaznam);
    }
}

/// Premenuje nový súbor na miesto starého – buď je tam starý, alebo celý nový. Vo Windows to
/// nejde, kým má súbor otvorené prehrávač; krátke zdržania (antivírus) sa počkajú.
fn premenuj(novy: &Path, cesta: &Path) -> Vysledok<()> {
    let mut pokus = 0;
    loop {
        match std::fs::rename(novy, cesta) {
            Ok(()) => {
                sync_priecinok(cesta);
                return Ok(());
            }
            Err(_) if pokus < 5 => {
                pokus += 1;
                std::thread::sleep(Duration::from_millis(300));
            }
            Err(e) => {
                let co = cesta
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                return Err(Chyba::Ine(format!(
                    "súbor {co} sa nedá nahradiť – je asi otvorený v prehrávači alebo chránený \
                     proti zápisu; zatvor ho a skús to znova ({e})"
                )));
            }
        }
    }
}

/// Prepíše malý súbor (.srt) presným obsahom `data`; odkaz ostane odkazom a vlastnosti ostanú.
pub fn prepis(cesta: &Path, data: &[u8]) -> Vysledok<()> {
    let ciel = skutocny(cesta)?;
    if len_na_citanie(&ciel) {
        return Err(Chyba::Ine("súbor je len na čítanie".into()));
    }
    let m = std::fs::metadata(&ciel)?;
    let p = Praca::zacni(&ciel)?;
    let mut f = OpenOptions::new().write(true).open(p.docasny())?;
    f.write_all(data)?;
    f.sync_all()?;
    drop(f);
    p.nahrad(&m)
}

/// Zvyšky po prerušenej Komete – len súbory z vlastných záznamov. Vráti súbory, ktoré sa podarilo
/// obnoviť (pôvodný chýbal, nový bol hotový a overený).
pub fn uprac_po_starte() -> Vec<PathBuf> {
    uprac_v(&priecinok())
}

fn uprac_v(d: &Path) -> Vec<PathBuf> {
    let mut obnovene = vec![];
    // iná Kometa práve pracuje: jej súbory sa nechajú
    if !d.is_dir() || !matches!(zamkni_v(d, &|| true), Ok(Some(_))) {
        return obnovene;
    }
    for e in std::fs::read_dir(d).into_iter().flatten().flatten() {
        let c = e.path();
        if c.extension().is_none_or(|x| x != "json") {
            continue;
        }
        let Some(z) = std::fs::read(&c)
            .ok()
            .and_then(|b| serde_json::from_slice::<Zaznam>(&b).ok())
        else {
            continue;
        };
        let nas = z.docasny.parent() == z.ciel.parent()
            && z.docasny
                .file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(PREDPONA));
        // odpojený disk: počká sa, kým bude späť
        if !nas || !z.docasny.parent().is_some_and(Path::is_dir) {
            continue;
        }
        let Ok(m) = std::fs::symlink_metadata(&z.docasny) else {
            let _ = std::fs::remove_file(&c);
            continue;
        };
        let hotovo = if std::fs::symlink_metadata(&z.ciel).is_ok() {
            std::fs::remove_file(&z.docasny).is_ok()
        } else if z.overeny > 0 && m.len() == z.overeny {
            let ok = std::fs::rename(&z.docasny, &z.ciel).is_ok();
            if ok {
                obnovene.push(z.ciel.clone());
            }
            ok
        } else {
            false // pôvodný súbor chýba a nový nie je celý: nič sa nemaže
        };
        if hotovo {
            let _ = std::fs::remove_file(&c);
        }
    }
    obnovene
}

// ---------------------------------------------------------------------------------------------
// Vlastnosti súboru
// ---------------------------------------------------------------------------------------------

/// Prenesie na nový súbor vlastníka, práva, rozšírené atribúty a časy pôvodného. Čo sa nedá
/// (cudzí vlastník, disk bez atribútov), sa vynechá – obsah je dôležitejší.
fn prenes_vlastnosti(m: &Metadata, z: &Path, na: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let nove = std::fs::metadata(na).ok().map(|n| (n.uid(), n.gid()));
        if nove != Some((m.uid(), m.gid())) {
            let _ = std::os::unix::fs::chown(na, Some(m.uid()), Some(m.gid()));
        }
        atributy::prenes(z, na);
    }
    #[cfg(not(unix))]
    let _ = z;
    // časy pred právami: súbor bez práva zápisu by sa už neotvoril
    if let Ok(f) = OpenOptions::new().write(true).open(na) {
        let mut t = std::fs::FileTimes::new();
        if let Ok(x) = m.accessed() {
            t = t.set_accessed(x);
        }
        if let Ok(x) = m.modified() {
            t = t.set_modified(x);
        }
        #[cfg(windows)]
        if let Ok(x) = m.created() {
            use std::os::windows::fs::FileTimesExt;
            t = t.set_created(x);
        }
        let _ = f.set_times(t);
    }
    let _ = std::fs::set_permissions(na, m.permissions());
    #[cfg(windows)]
    windows_atributy(m, na);
}

/// Skrytý, systémový, archivovať, neindexovať.
#[cfg(windows)]
fn windows_atributy(m: &Metadata, na: &Path) {
    use std::os::windows::fs::MetadataExt;
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::{SetFileAttributesW, FILE_FLAGS_AND_ATTRIBUTES};
    const PRENASANE: u32 = 0x2 | 0x4 | 0x20 | 0x2000;
    let a = m.file_attributes() & PRENASANE;
    // bez príznakov = FILE_ATTRIBUTE_NORMAL
    let a = FILE_FLAGS_AND_ATTRIBUTES(if a == 0 { 0x80 } else { a });
    // SAFETY: cesta je ukončená nulou a platí počas volania
    let _ = unsafe { SetFileAttributesW(&HSTRING::from(na.as_os_str()), a) };
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod atributy {
    //! Rozšírené atribúty (značky súborov, na Linuxe aj ACL).
    use std::ffi::{CStr, CString};
    use std::os::unix::ffi::OsStrExt;
    use std::path::Path;

    #[cfg(target_os = "linux")]
    unsafe fn zoznam(c: &CStr, b: &mut [u8]) -> isize {
        libc::listxattr(c.as_ptr(), b.as_mut_ptr().cast(), b.len())
    }
    #[cfg(target_os = "macos")]
    unsafe fn zoznam(c: &CStr, b: &mut [u8]) -> isize {
        libc::listxattr(c.as_ptr(), b.as_mut_ptr().cast(), b.len(), 0)
    }
    #[cfg(target_os = "linux")]
    unsafe fn citaj(c: &CStr, n: &CStr, b: &mut [u8]) -> isize {
        libc::getxattr(c.as_ptr(), n.as_ptr(), b.as_mut_ptr().cast(), b.len())
    }
    #[cfg(target_os = "macos")]
    unsafe fn citaj(c: &CStr, n: &CStr, b: &mut [u8]) -> isize {
        libc::getxattr(c.as_ptr(), n.as_ptr(), b.as_mut_ptr().cast(), b.len(), 0, 0)
    }
    #[cfg(target_os = "linux")]
    unsafe fn pis(c: &CStr, n: &CStr, b: &[u8]) {
        libc::setxattr(c.as_ptr(), n.as_ptr(), b.as_ptr().cast(), b.len(), 0);
    }
    #[cfg(target_os = "macos")]
    unsafe fn pis(c: &CStr, n: &CStr, b: &[u8]) {
        libc::setxattr(c.as_ptr(), n.as_ptr(), b.as_ptr().cast(), b.len(), 0, 0);
    }

    pub fn prenes(z: &Path, na: &Path) {
        let c = |p: &Path| CString::new(p.as_os_str().as_bytes());
        let (Ok(z), Ok(na)) = (c(z), c(na)) else {
            return;
        };
        let mut mena = vec![0u8; 64 << 10];
        // SAFETY: cesty a mená sú ukončené nulou, dĺžky zodpovedajú poliam
        let n = unsafe { zoznam(&z, &mut mena) };
        if n <= 0 {
            return;
        }
        for meno in mena[..n as usize].split_inclusive(|&b| b == 0) {
            let Ok(meno) = CStr::from_bytes_with_nul(meno) else {
                continue;
            };
            let mut hodnota = vec![0u8; 64 << 10];
            // SAFETY: ako vyššie
            unsafe {
                let n = citaj(&z, meno, &mut hodnota);
                if n >= 0 {
                    pis(&na, meno, &hodnota[..n as usize]);
                }
            }
        }
    }
}

#[cfg(all(unix, not(any(target_os = "linux", target_os = "macos"))))]
mod atributy {
    pub fn prenes(_: &std::path::Path, _: &std::path::Path) {}
}

// ---------------------------------------------------------------------------------------------
// Zmeny, ktoré na čase súboru nevidno
// ---------------------------------------------------------------------------------------------

static ZMENY: LazyLock<Mutex<HashMap<PathBuf, u64>>> = LazyLock::new(Default::default);

fn zaznamenaj_zmenu(cesta: &Path) {
    *ZMENY
        .lock()
        .unwrap()
        .entry(cesta.to_path_buf())
        .or_default() += 1;
}

/// Koľkokrát Kometa od spustenia súbor nahradila. Čas zmeny pritom ostáva, preto to patrí ku
/// každému odtlačku, podľa ktorého sa niečo pamätá.
pub fn pocet_zmien(cesta: &Path) -> u64 {
    let z = ZMENY.lock().unwrap();
    if z.is_empty() {
        return 0;
    }
    skutocny(cesta)
        .ok()
        .and_then(|c| z.get(&c).copied())
        .unwrap_or(0)
}

#[cfg(test)]
mod testy {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn priecinok(meno: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kometa-nahrad-{meno}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("zaznamy")).unwrap();
        d
    }

    fn mena(d: &Path) -> Vec<String> {
        let mut m: Vec<String> = std::fs::read_dir(d)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|m| m != "zaznamy")
            .collect();
        m.sort();
        m
    }

    #[test]
    fn casy_a_prava_ostanu() {
        let d = priecinok("casy");
        let f = d.join("a.srt");
        std::fs::write(&f, "staré").unwrap();
        let cas = SystemTime::UNIX_EPOCH + Duration::from_secs(1_500_000_000);
        File::options()
            .write(true)
            .open(&f)
            .unwrap()
            .set_times(
                std::fs::FileTimes::new()
                    .set_modified(cas)
                    .set_accessed(cas),
            )
            .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o640)).unwrap();
        }
        let vytvorene = std::fs::metadata(&f).unwrap().created().ok();
        prepis(&f, b"nov\xC3\xA9").unwrap();
        let m = std::fs::metadata(&f).unwrap();
        assert_eq!(m.modified().unwrap(), cas);
        assert_eq!(m.accessed().unwrap(), cas);
        assert_eq!(std::fs::read(&f).unwrap(), "nové".as_bytes());
        assert_eq!(mena(&d), ["a.srt"]);
        assert_eq!(pocet_zmien(&f), 1);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(m.permissions().mode() & 0o777, 0o640);
        }
        if cfg!(windows) {
            assert_eq!(m.created().ok(), vytvorene);
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn rozsirene_atributy_ostanu() {
        use std::ffi::CString;
        use std::os::unix::ffi::OsStrExt;
        let d = priecinok("atributy");
        let f = d.join("a.srt");
        std::fs::write(&f, "x").unwrap();
        let c = CString::new(f.as_os_str().as_bytes()).unwrap();
        // SAFETY: mená sú ukončené nulou a dĺžky sedia
        let ok = unsafe {
            libc::setxattr(
                c.as_ptr(),
                c"user.moje".as_ptr(),
                b"ano".as_ptr().cast(),
                3,
                0,
            ) == 0
        };
        if ok {
            prepis(&f, b"y").unwrap();
            let mut b = [0u8; 8];
            // SAFETY: ako vyššie
            let n = unsafe {
                libc::getxattr(c.as_ptr(), c"user.moje".as_ptr(), b.as_mut_ptr().cast(), 8)
            };
            assert_eq!(&b[..n.max(0) as usize], b"ano");
        }
        let _ = std::fs::remove_dir_all(&d);
    }

    #[cfg(unix)]
    #[test]
    fn odkaz_ostane_odkazom() {
        let d = priecinok("odkaz");
        std::fs::create_dir_all(d.join("inde")).unwrap();
        std::fs::write(d.join("inde/a.srt"), "staré").unwrap();
        std::os::unix::fs::symlink("inde/a.srt", d.join("b.srt")).unwrap();
        prepis(&d.join("b.srt"), b"nove").unwrap();
        assert!(std::fs::symlink_metadata(d.join("b.srt"))
            .unwrap()
            .is_symlink());
        assert_eq!(std::fs::read(d.join("inde/a.srt")).unwrap(), b"nove");
        assert_eq!(mena(&d.join("inde")), ["a.srt"]);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn len_na_citanie_sa_neprepise() {
        let d = priecinok("citanie");
        let f = d.join("a.srt");
        std::fs::write(&f, "staré").unwrap();
        let povodne = std::fs::metadata(&f).unwrap().permissions();
        let mut p = povodne.clone();
        p.set_readonly(true);
        std::fs::set_permissions(&f, p).unwrap();
        assert!(len_na_citanie(&f));
        assert!(prepis(&f, b"nove").is_err());
        assert_eq!(std::fs::read(&f).unwrap(), "staré".as_bytes());
        assert_eq!(mena(&d), ["a.srt"]);
        std::fs::set_permissions(&f, povodne).unwrap();
        assert!(!len_na_citanie(&f));
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn zvysky_po_preruseni_len_vlastne() {
        let d = priecinok("zvysky");
        let z = d.join("zaznamy");
        let zaloz = |meno: &str, ciel: Option<&str>, overeny: bool| {
            let c = d.join(meno);
            if let Some(t) = ciel {
                std::fs::write(&c, t).unwrap();
            }
            let p = Praca::zacni_v(&z, &c).unwrap();
            std::fs::write(p.docasny(), "novy").unwrap();
            p.zapis(if overeny { 4 } else { 0 }).unwrap();
            let t = p.docasny().to_path_buf();
            std::mem::forget(p); // program sa prerušil
            t
        };
        let a = zaloz("a.mkv", Some("stary"), true);
        zaloz("b.mkv", None, true);
        let c = zaloz("c.mkv", None, false);
        let cudzi = d.join(".kometa-titulky-cudzi.mkv");
        std::fs::write(&cudzi, "x").unwrap();
        // kým pracuje iná Kometa, nič sa nemení
        let zamok = zamkni_v(&z, &|| true).unwrap().unwrap();
        assert!(matches!(zamkni_v(&z, &|| true), Err(Chyba::Pauza)));
        assert!(uprac_v(&z).is_empty() && a.exists());
        drop(zamok);
        assert_eq!(uprac_v(&z), [d.join("b.mkv")]);
        assert!(!a.exists(), "zvyšok pri existujúcom videu preč");
        assert_eq!(std::fs::read(d.join("a.mkv")).unwrap(), b"stary");
        assert_eq!(std::fs::read(d.join("b.mkv")).unwrap(), b"novy", "obnovené");
        assert!(c.exists(), "nedokončený bez pôvodného sa nemaže");
        assert!(cudzi.exists(), "bez záznamu sa nič nemaže");
        assert_eq!(uprac_v(&z), Vec::<PathBuf>::new());
        assert!(c.exists());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn docasne_subory_sa_nestretnu() {
        let d = priecinok("dva");
        let f = d.join(format!("{}.mkv", "č".repeat(110)));
        std::fs::write(&f, "stary").unwrap();
        let (a, b) = (
            Praca::zacni_v(&d.join("zaznamy"), &f).unwrap(),
            Praca::zacni_v(&d.join("zaznamy"), &f).unwrap(),
        );
        assert_ne!(a.docasny(), b.docasny());
        let m = a.docasny().file_name().unwrap().to_string_lossy();
        assert!(m.len() < 60 && m.ends_with(".mkv"), "{m}");
        drop((a, b));
        assert_eq!(mena(&d).len(), 1, "zahodené dočasné súbory sú preč");
        assert!(mena(&d.join("zaznamy")).is_empty());
        // súbor sa nedá nahradiť (tu: na jeho mieste je priečinok): dočasný zmizne
        let ciel = d.join("priecinok");
        std::fs::create_dir_all(ciel.join("x")).unwrap();
        let m = std::fs::metadata(&f).unwrap();
        let p = Praca::zacni_v(&d.join("zaznamy"), &ciel).unwrap();
        let e = p.nahrad(&m).unwrap_err().to_string();
        assert!(e.contains("sa nedá nahradiť"), "{e}");
        assert_eq!(mena(&d).len(), 2);
        let _ = std::fs::remove_dir_all(&d);
    }
}
