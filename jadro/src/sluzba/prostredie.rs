//! Čo služba potrebuje od operačného systému: výber priečinka a súboru, schránka, otvorenie
//! priečinka. Aplikácia Tauri dá vlastné (natívne dialógy okna); bez nej sa použijú nástroje
//! systému – PowerShell vo Windows, AppleScript v macOS, zenity/kdialog v Linuxe – bez ďalších knižníc.

use std::path::Path;
use std::process::{Command, Stdio};

pub trait Prostredie: Send + Sync {
    /// Výber priečinka; prázdny reťazec = zrušené.
    fn vyber_priecinok(&self, zaciatok: &str) -> String;
    /// Výber videa na doplnenie zvukových stôp.
    fn vyber_video(&self, zaciatok: &str) -> String;
    fn schranka(&self) -> String;
    /// Otvorí priečinok, prípadne v ňom označí súbor.
    fn otvor(&self, priecinok: &Path, oznac: Option<&Path>);
    /// Výber priečinka, kam sa ukladajú konverzie. Prázdny reťazec = zrušené.
    fn vyber_priecinok_konverzie(&self, zaciatok: &str) -> String {
        vyber_priecinok_konverzie(zaciatok)
    }
    /// Výber súborov (alebo priečinkov) na konverziu – viac naraz. Prázdne = zrušené.
    fn vyber_na_konverziu(&self, priecinky: bool, zaciatok: &str) -> Vec<String> {
        vyber_na_konverziu(priecinky, zaciatok)
    }
    /// Výber zvukových súborov (alebo priečinkov) na konverziu zvuku. Prázdne = zrušené.
    fn vyber_zvuk(&self, priecinky: bool, zaciatok: &str) -> Vec<String> {
        vyber_suborov(&VYBER_ZVUKU, priecinky, zaciatok, "KOMETA_SKUSKA_VYBER")
    }
    /// Výber pre napaľovanie: `druh` „subory“, „priecinok“ (súbory a priečinky na dátový disk),
    /// „obraz“ (obraz ISO), „zvuk“, „zvuk_priecinok“ (skladby na zvukové CD).
    fn vyber_na_disk(&self, druh: &str, zaciatok: &str) -> Vec<String> {
        let (v, priecinky) = vyber_napalovania(druh);
        vyber_suborov(v, priecinky, zaciatok, "KOMETA_SKUSKA_VYBER")
    }
    /// Výber obrázka obalu (JPEG, PNG). Prázdny reťazec = zrušené.
    fn vyber_obrazok(&self, zaciatok: &str) -> String {
        vyber_obrazok(zaciatok)
    }
    /// Výber videí a titulkov (alebo priečinkov) na preklad titulkov. Prázdne = zrušené.
    fn vyber_na_preklad(&self, priecinky: bool, zaciatok: &str) -> Vec<String> {
        vyber_suborov(
            &VYBER_NA_PREKLAD,
            priecinky,
            zaciatok,
            "KOMETA_SKUSKA_VYBER",
        )
    }
    /// Otvorí súbor v predvolenej aplikácii (prehľad kurzu v prehliadači).
    fn spusti_subor(&self, subor: &Path) {
        otvor_v_systeme(subor);
    }

    /// Dá sa schránka sledovať na pozadí? (Len aplikácia – lacné čítanie schránky.)
    fn sleduje_schranku(&self) -> bool {
        false
    }
    /// Poradové číslo poslednej zmeny schránky, ak ho systém dáva (Windows). Strážca potom
    /// číta obsah schránky len po zmene.
    fn zmena_schranky(&self) -> Option<u64> {
        None
    }
    /// Krátke systémové oznámenie (aj keď je okno v pozadí).
    fn oznam(&self, _nadpis: &str, _text: &str) {}
    /// Oznámenie, po ktorého kliknutí sa okno ukáže na karte `stranka` („schranka“,
    /// „stahovanie“) – aplikácia vtedy zavolá [`super::Sluzba::ukaz_stranku`].
    fn oznam_so_strankou(&self, nadpis: &str, text: &str, stranka: &str) {
        let _ = stranka;
        self.oznam(nadpis, text);
    }

    /// Zavrie Kometu (pred inštaláciou aktualizácie). Aplikácia zavrie okno a uloží front.
    fn ukonci(&self) {
        std::process::exit(0);
    }

    /// Má prostredie vlastné okno prehliadača (na kurzy po prihlásení)?
    fn ma_prehliadac(&self) -> bool {
        false
    }
    /// Otvorí (alebo prenesie na adresu) okno prehliadača kurzov.
    fn prehliadac_otvor(&self, _url: &str) -> Result<(), String> {
        Err("Prehliadač kurzov je len v aplikácii Kometa.".into())
    }
    /// Adresa a titulok stránky v okne prehliadača (None = okno je zatvorené).
    fn prehliadac_stranka(&self) -> Option<(String, String)> {
        None
    }
    /// Spustí skript na stránke v prehliadači a vráti jeho výsledok ako JSON (najviac ~15 s).
    fn prehliadac_skript(&self, _js: &str) -> Result<String, String> {
        Err("Prehliadač kurzov nie je otvorený.".into())
    }
    /// Cookies prehliadača pre adresu: (adresa, „meno=hodnota; Domain=…; Path=…“).
    fn prehliadac_cookies(&self, _url: &str) -> Vec<(String, String)> {
        vec![]
    }
}

/// Nástroje operačného systému (okno v prehliadači, príkazový riadok).
pub struct Systemove;

/// Pre skúšky: schránka zo súboru (`KOMETA_SKUSKA_SCHRANKA`) a „prehliadač“ z priečinka
/// (`KOMETA_SKUSKA_PREHLIADAC`: adresa.txt, zber.json, cookies.json).
fn skuska(k: &str) -> Option<String> {
    std::env::var(k).ok().filter(|v| !v.is_empty())
}

fn skuska_prehliadaca(subor: &str) -> Option<std::path::PathBuf> {
    skuska("KOMETA_SKUSKA_PREHLIADAC").map(|d| Path::new(&d).join(subor))
}

pub(crate) fn spusti(prikaz: &str, argumenty: &[&str]) -> Option<String> {
    let mut c = Command::new(prikaz);
    c.args(argumenty).stdin(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // bez okna konzoly
    }
    let o = c.output().ok()?;
    o.status.success().then(|| {
        String::from_utf8_lossy(&o.stdout)
            .trim_end_matches(['\r', '\n'])
            .to_string()
    })
}

#[cfg(windows)]
pub(crate) fn powershell(skript: &str) -> Option<String> {
    let s = format!("[Console]::OutputEncoding=[Text.Encoding]::UTF8;{skript}");
    spusti(
        "powershell.exe",
        &["-NoProfile", "-NonInteractive", "-STA", "-Command", &s],
    )
}

#[cfg(windows)]
pub(crate) fn ps_retazec(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

#[cfg(target_os = "macos")]
fn as_retazec(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

impl Prostredie for Systemove {
    fn oznam_so_strankou(&self, nadpis: &str, text: &str, stranka: &str) {
        // pre skúšky: oznámenia sa zapíšu do súboru (nadpis, text, karta po kliknutí)
        if let Some(f) = skuska("KOMETA_SKUSKA_OZNAMENIA") {
            use std::io::Write;
            if let Ok(mut s) = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(f)
            {
                let _ = writeln!(s, "{nadpis}\t{text}\t{stranka}");
            }
        }
    }

    fn sleduje_schranku(&self) -> bool {
        skuska("KOMETA_SKUSKA_SCHRANKA").is_some()
    }

    fn ma_prehliadac(&self) -> bool {
        skuska("KOMETA_SKUSKA_PREHLIADAC").is_some()
    }

    fn prehliadac_otvor(&self, url: &str) -> Result<(), String> {
        let f = skuska_prehliadaca("adresa.txt")
            .ok_or("Prehliadač kurzov je len v aplikácii Kometa.")?;
        std::fs::write(f, url).map_err(|e| e.to_string())
    }

    fn prehliadac_stranka(&self) -> Option<(String, String)> {
        let a = std::fs::read_to_string(skuska_prehliadaca("adresa.txt")?).ok()?;
        Some((a, "Skúška".into()))
    }

    fn prehliadac_skript(&self, js: &str) -> Result<String, String> {
        // skúška s „mostom“: skript vykoná ozajstný prehliadač skúšky (súbor požiadavky → odpoveď)
        if skuska_prehliadaca("most").is_some_and(|m| m.exists()) {
            static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
            let n = N.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            let dir = skuska_prehliadaca("").ok_or("bez priečinka skúšky")?;
            let docasny = dir.join(format!("poziadavka-{n}.tmp"));
            std::fs::write(&docasny, js).map_err(|e| e.to_string())?;
            std::fs::rename(&docasny, dir.join(format!("poziadavka-{n}.js")))
                .map_err(|e| e.to_string())?;
            let odpoved = dir.join(format!("odpoved-{n}.json"));
            for _ in 0..600 {
                if let Ok(t) = std::fs::read_to_string(&odpoved) {
                    let _ = std::fs::remove_file(&odpoved);
                    return Ok(t);
                }
                std::thread::sleep(std::time::Duration::from_millis(30));
            }
            return Err("Stránka neodpovedá.".into());
        }
        // skúška: skript sa uloží (skúška ho spustí v ozajstnom prehliadači), odpoveď je zo súboru
        if let Some(f) = skuska_prehliadaca("skript.js") {
            let _ = std::fs::write(f, js);
        }
        let subor = if js.contains("kometaPrihlasenie") {
            "prihlasenie.json"
        } else {
            "zber.json"
        };
        let f = skuska_prehliadaca(subor).ok_or("Prehliadač kurzov nie je otvorený.")?;
        std::fs::read_to_string(f).map_err(|e| e.to_string())
    }

    fn prehliadac_cookies(&self, url: &str) -> Vec<(String, String)> {
        let Some(t) =
            skuska_prehliadaca("cookies.json").and_then(|f| std::fs::read_to_string(f).ok())
        else {
            return vec![];
        };
        let vsetky: Vec<(String, String)> = serde_json::from_str(&t).unwrap_or_default();
        let host = |u: &str| {
            url::Url::parse(u)
                .ok()
                .and_then(|x| x.host_str().map(str::to_string))
        };
        vsetky
            .into_iter()
            .filter(|(u, _)| host(u) == host(url))
            .collect()
    }

    fn vyber_priecinok(&self, zaciatok: &str) -> String {
        #[cfg(windows)]
        {
            let s = format!(
                "Add-Type -AssemblyName System.Windows.Forms;$d=New-Object System.Windows.Forms.FolderBrowserDialog;\
                 $d.Description='Kam ukladať stiahnuté súbory';$d.UseDescriptionForTitle=$true;$d.SelectedPath={};\
                 if($d.ShowDialog() -eq 'OK'){{$d.SelectedPath}}",
                ps_retazec(zaciatok)
            );
            powershell(&s).unwrap_or_default()
        }
        #[cfg(target_os = "macos")]
        {
            let mut s = String::from(
                "POSIX path of (choose folder with prompt \"Kam ukladať stiahnuté súbory\"",
            );
            if Path::new(zaciatok).is_dir() {
                s.push_str(&format!(
                    " default location (POSIX file {})",
                    as_retazec(zaciatok)
                ));
            }
            s.push(')');
            spusti("osascript", &["-e", &s])
                .map(|p| p.trim_end_matches('/').to_string())
                .unwrap_or_default()
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let z = format!("{}/", zaciatok.trim_end_matches('/'));
            spusti(
                "zenity",
                &[
                    "--file-selection",
                    "--directory",
                    "--title=Kam ukladať stiahnuté súbory",
                    &format!("--filename={z}"),
                ],
            )
            .or_else(|| spusti("kdialog", &["--getexistingdirectory", zaciatok]))
            .unwrap_or_default()
        }
    }

    fn vyber_video(&self, zaciatok: &str) -> String {
        #[cfg(windows)]
        {
            let s = format!(
                "Add-Type -AssemblyName System.Windows.Forms;$d=New-Object System.Windows.Forms.OpenFileDialog;\
                 $d.Filter='Video (*.mkv;*.mp4;*.webm;*.mov;*.m4v)|*.mkv;*.mp4;*.webm;*.mov;*.m4v|Všetky súbory (*.*)|*.*';\
                 $d.InitialDirectory={};if($d.ShowDialog() -eq 'OK'){{$d.FileName}}",
                ps_retazec(zaciatok)
            );
            powershell(&s).unwrap_or_default()
        }
        #[cfg(target_os = "macos")]
        {
            let _ = zaciatok;
            spusti(
                "osascript",
                &[
                    "-e",
                    "POSIX path of (choose file with prompt \"Vyber stiahnuté video\")",
                ],
            )
            .unwrap_or_default()
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let z = format!("{}/", zaciatok.trim_end_matches('/'));
            spusti(
                "zenity",
                &[
                    "--file-selection",
                    "--title=Vyber stiahnuté video",
                    &format!("--filename={z}"),
                    "--file-filter=Video | *.mkv *.mp4 *.webm *.mov *.m4v",
                    "--file-filter=Všetky súbory | *",
                ],
            )
            .or_else(|| {
                spusti(
                    "kdialog",
                    &[
                        "--getopenfilename",
                        zaciatok,
                        "*.mkv *.mp4 *.webm *.mov *.m4v",
                    ],
                )
            })
            .unwrap_or_default()
        }
    }

    fn schranka(&self) -> String {
        if let Some(f) = skuska("KOMETA_SKUSKA_SCHRANKA") {
            return std::fs::read_to_string(f).unwrap_or_default();
        }
        #[cfg(windows)]
        {
            powershell("Get-Clipboard -Raw").unwrap_or_default()
        }
        #[cfg(target_os = "macos")]
        {
            spusti("pbpaste", &[]).unwrap_or_default()
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            spusti("wl-paste", &["--no-newline"])
                .or_else(|| spusti("xclip", &["-selection", "clipboard", "-o"]))
                .or_else(|| spusti("xsel", &["--clipboard", "--output"]))
                .unwrap_or_default()
        }
    }

    fn otvor(&self, priecinok: &Path, oznac: Option<&Path>) {
        let _ = std::fs::create_dir_all(priecinok);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // Prieskumník chce `/select,"cesta"` doslova. Úvodzovky okolo celého argumentu, ktoré
            // pridá Command::arg pri medzerách v názve, nepochopí a otvorí predvolený priečinok.
            let mut c = Command::new("explorer.exe");
            match oznac {
                Some(s) => c.raw_arg(argument_oznac(s)),
                None => c.raw_arg(format!("\"{}\"", priecinok.display())),
            };
            c.creation_flags(0x0800_0000);
            let _ = c
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
        #[cfg(target_os = "macos")]
        {
            match oznac {
                Some(s) => spusti("open", &["-R", &s.to_string_lossy()]),
                None => spusti("open", &[&priecinok.to_string_lossy()]),
            };
        }
        #[cfg(not(any(windows, target_os = "macos")))]
        {
            let _ = oznac;
            let p = priecinok.to_string_lossy().into_owned();
            let _ = Command::new("xdg-open")
                .arg(p)
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn();
        }
    }
}

/// Výber priečinka pre konverzie dialógom systému. Pre skúšky (`KOMETA_SKUSKA_PRIECINOK`) sa
/// cesta prečíta zo súboru.
pub fn vyber_priecinok_konverzie(zaciatok: &str) -> String {
    if let Some(f) = skuska("KOMETA_SKUSKA_PRIECINOK") {
        return std::fs::read_to_string(f)
            .unwrap_or_default()
            .trim()
            .to_string();
    }
    let nadpis = "Kam ukladať konverzie";
    #[cfg(windows)]
    {
        let s = format!(
            "Add-Type -AssemblyName System.Windows.Forms;$d=New-Object System.Windows.Forms.FolderBrowserDialog;\
             $d.Description='{nadpis}';$d.UseDescriptionForTitle=$true;$d.ShowNewFolderButton=$true;$d.SelectedPath={};\
             if($d.ShowDialog() -eq 'OK'){{$d.SelectedPath}}",
            ps_retazec(zaciatok)
        );
        powershell(&s).unwrap_or_default()
    }
    #[cfg(target_os = "macos")]
    {
        let mut s = format!("POSIX path of (choose folder with prompt \"{nadpis}\"");
        if Path::new(zaciatok).is_dir() {
            s.push_str(&format!(
                " default location (POSIX file {})",
                as_retazec(zaciatok)
            ));
        }
        s.push(')');
        spusti("osascript", &["-e", &s])
            .map(|p| p.trim_end_matches('/').to_string())
            .unwrap_or_default()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let z = format!("{}/", zaciatok.trim_end_matches('/'));
        spusti(
            "zenity",
            &[
                "--file-selection",
                "--directory",
                &format!("--title={nadpis}"),
                &format!("--filename={z}"),
            ],
        )
        .or_else(|| spusti("kdialog", &["--getexistingdirectory", zaciatok]))
        .unwrap_or_default()
    }
}

/// Čo vyberá dialóg súborov: nadpisy, filter a prípony.
pub struct Vyber<'a> {
    pub nadpis_suborov: &'a str,
    pub nadpis_priecinka: &'a str,
    pub filter: &'a str,
    pub pripony: &'a [&'a str],
    /// viac súborov naraz
    pub viac: bool,
}

/// Výber pre Konverziu videa.
pub const VYBER_VIDEA: Vyber<'static> = Vyber {
    nadpis_suborov: "Videá a zvuk na konverziu",
    nadpis_priecinka: "Priečinok s videami na konverziu",
    filter: "Video a zvuk",
    pripony: &super::konverzia::PRIPONY,
    viac: true,
};

/// Výber pre Konverziu zvuku.
pub const VYBER_ZVUKU: Vyber<'static> = Vyber {
    nadpis_suborov: "Zvukové súbory na konverziu",
    nadpis_priecinka: "Priečinok s hudbou na konverziu",
    filter: "Zvuk",
    pripony: &super::zvuk::PRIPONY,
    viac: true,
};

/// Výber súborov a priečinkov na dátový disk.
pub const VYBER_NA_DISK: Vyber<'static> = Vyber {
    nadpis_suborov: "Súbory na disk",
    nadpis_priecinka: "Priečinok na disk",
    filter: "",
    pripony: &[],
    viac: true,
};

/// Výber obrazu ISO na napálenie.
pub const VYBER_OBRAZU: Vyber<'static> = Vyber {
    nadpis_suborov: "Obraz disku ISO na napálenie",
    nadpis_priecinka: "Obraz disku ISO na napálenie",
    filter: "Obraz disku ISO",
    pripony: &["iso"],
    viac: false,
};

/// Výber skladieb na zvukové CD.
pub const VYBER_SKLADIEB: Vyber<'static> = Vyber {
    nadpis_suborov: "Skladby na zvukové CD",
    nadpis_priecinka: "Priečinok so skladbami na zvukové CD",
    filter: "Zvuk",
    pripony: &super::zvuk::PRIPONY,
    viac: true,
};

/// Výber pre napaľovanie podľa druhu: (výber, priečinky).
pub fn vyber_napalovania(druh: &str) -> (&'static Vyber<'static>, bool) {
    match druh {
        "priecinok" => (&VYBER_NA_DISK, true),
        "obraz" => (&VYBER_OBRAZU, false),
        "zvuk" => (&VYBER_SKLADIEB, false),
        "zvuk_priecinok" => (&VYBER_SKLADIEB, true),
        _ => (&VYBER_NA_DISK, false),
    }
}

/// Výber pre kartu Titulky a preklad.
pub const VYBER_NA_PREKLAD: Vyber<'static> = Vyber {
    nadpis_suborov: "Videá alebo titulky na preklad",
    nadpis_priecinka: "Priečinok s videami na preklad",
    filter: "Video a titulky",
    pripony: &super::preklady::PRIPONY,
    viac: true,
};

/// Výber obrázka obalu.
pub const VYBER_OBALU: Vyber<'static> = Vyber {
    nadpis_suborov: "Obrázok obalu",
    nadpis_priecinka: "Obrázok obalu",
    filter: "Obrázky JPEG a PNG",
    pripony: &["jpg", "jpeg", "png"],
    viac: false,
};

/// Výber súborov alebo priečinka na konverziu dialógom systému (PowerShell, AppleScript,
/// zenity/kdialog). Pre skúšky (`KOMETA_SKUSKA_VYBER`) sa cesty prečítajú zo súboru.
pub fn vyber_na_konverziu(priecinky: bool, zaciatok: &str) -> Vec<String> {
    vyber_suborov(&VYBER_VIDEA, priecinky, zaciatok, "KOMETA_SKUSKA_VYBER")
}

/// Výber obrázka obalu. Pre skúšky (`KOMETA_SKUSKA_OBRAZOK`) sa cesta prečíta zo súboru.
pub fn vyber_obrazok(zaciatok: &str) -> String {
    vyber_suborov(&VYBER_OBALU, false, zaciatok, "KOMETA_SKUSKA_OBRAZOK")
        .into_iter()
        .next()
        .unwrap_or_default()
}

/// Výber súborov alebo priečinka dialógom systému. `skuska` – premenná prostredia so súborom,
/// z ktorého skúšky podstrčia vybrané cesty.
pub fn vyber_suborov(v: &Vyber, priecinky: bool, zaciatok: &str, skuska_env: &str) -> Vec<String> {
    let riadky = |t: String| -> Vec<String> {
        t.lines()
            .map(|r| r.trim().trim_end_matches('/').to_string())
            .filter(|r| !r.is_empty())
            .collect()
    };
    if let Some(f) = skuska(skuska_env) {
        return riadky(std::fs::read_to_string(f).unwrap_or_default());
    }
    #[cfg(windows)]
    {
        let s = if priecinky {
            format!(
                "Add-Type -AssemblyName System.Windows.Forms;$d=New-Object System.Windows.Forms.FolderBrowserDialog;\
                 $d.Description='{}';$d.UseDescriptionForTitle=$true;$d.SelectedPath={};\
                 if($d.ShowDialog() -eq 'OK'){{$d.SelectedPath}}",
                v.nadpis_priecinka,
                ps_retazec(zaciatok)
            )
        } else {
            let maska: Vec<String> = v.pripony.iter().map(|p| format!("*.{p}")).collect();
            let filter = if maska.is_empty() {
                "Všetky súbory (*.*)|*.*".to_string()
            } else {
                format!("{}|{}|Všetky súbory (*.*)|*.*", v.filter, maska.join(";"))
            };
            format!(
                "Add-Type -AssemblyName System.Windows.Forms;$d=New-Object System.Windows.Forms.OpenFileDialog;\
                 $d.Multiselect=${};$d.Title='{}';\
                 $d.Filter='{}';\
                 $d.InitialDirectory={};if($d.ShowDialog() -eq 'OK'){{$d.FileNames -join \"`n\"}}",
                if v.viac { "true" } else { "false" },
                v.nadpis_suborov,
                filter,
                ps_retazec(zaciatok)
            )
        };
        riadky(powershell(&s).unwrap_or_default())
    }
    #[cfg(target_os = "macos")]
    {
        let _ = zaciatok;
        let s = if priecinky {
            format!(
                "POSIX path of (choose folder with prompt \"{}\")",
                v.nadpis_priecinka
            )
        } else if v.viac {
            format!(
                "set f to choose file with prompt \"{}\" with multiple selections allowed\n\
                 set t to \"\"\nrepeat with x in f\nset t to t & POSIX path of x & linefeed\nend repeat\nreturn t",
                v.nadpis_suborov
            )
        } else {
            format!(
                "POSIX path of (choose file with prompt \"{}\")",
                v.nadpis_suborov
            )
        };
        riadky(spusti("osascript", &["-e", &s]).unwrap_or_default())
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let z = format!("{}/", zaciatok.trim_end_matches('/'));
        let vyber = if priecinky {
            spusti(
                "zenity",
                &[
                    "--file-selection",
                    "--directory",
                    &format!("--title={}", v.nadpis_priecinka),
                    &format!("--filename={z}"),
                ],
            )
            .or_else(|| spusti("kdialog", &["--getexistingdirectory", zaciatok]))
        } else {
            let maska: Vec<String> = v.pripony.iter().map(|p| format!("*.{p}")).collect();
            let filter = format!("--file-filter={} | {}", v.filter, maska.join(" "));
            let mut a = vec!["--file-selection", "--separator=\n"];
            if v.viac {
                a.push("--multiple");
            }
            let nadpis = format!("--title={}", v.nadpis_suborov);
            let meno = format!("--filename={z}");
            a.extend([nadpis.as_str(), meno.as_str()]);
            if !maska.is_empty() {
                a.push(filter.as_str());
            }
            spusti("zenity", &a).or_else(|| {
                let mut k = vec!["--getopenfilename", zaciatok];
                if v.viac {
                    k.extend(["--multiple", "--separate-output"]);
                }
                spusti("kdialog", &k)
            })
        };
        riadky(vyber.unwrap_or_default())
    }
}

/// Otvorí súbor v aplikácii, ktorú má systém preň nastavenú. Pre skúšky
/// (`KOMETA_SKUSKA_OTVOR`) sa cesta len zapíše do súboru.
pub fn otvor_v_systeme(subor: &Path) {
    if let Some(z) = skuska("KOMETA_SKUSKA_OTVOR") {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(z)
        {
            let _ = writeln!(f, "{}", subor.display());
        }
        return;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("explorer.exe")
            .raw_arg(format!("\"{}\"", subor.display()))
            .creation_flags(0x0800_0000)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        spusti("open", &[&subor.to_string_lossy()]);
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = Command::new("xdg-open")
            .arg(subor)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}

/// Argument Prieskumníka, ktorý otvorí priečinok a označí v ňom súbor.
pub fn argument_oznac(subor: &Path) -> String {
    format!("/select,\"{}\"", subor.display())
}

#[cfg(test)]
mod testy {
    use super::*;

    #[test]
    fn prieskumnik_oznac() {
        let p = Path::new(r"D:\DOKUMENTY\Videos\Kometa\Výhľad z Lomnického štítu.mkv");
        assert_eq!(
            argument_oznac(p),
            r#"/select,"D:\DOKUMENTY\Videos\Kometa\Výhľad z Lomnického štítu.mkv""#
        );
    }
}
