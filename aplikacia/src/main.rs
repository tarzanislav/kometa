//! Kometa – aplikácia: rozhranie z `jadro/webui` v natívnom okne (Tauri), jadro v Ruste.
//!
//! Okno sa s jadrom rozpráva jediným príkazom `volaj(metoda, args)` – rovnaké metódy a tvary dát
//! ponúka `kometa okno` cez lokálny server, takže rozhranie je pre obe okná to isté.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use kometa_jadro::sluzba::kurzy;
use kometa_jadro::sluzba::prostredie::{self, Prostredie, Systemove};
use kometa_jadro::sluzba::Sluzba;
use serde_json::Value;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tauri::webview::DownloadEvent;
use tauri::{Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_notification::NotificationExt;

/// Okno prehliadača kurzov – bežná stránka bez prístupu k jadru (žiadne povolenia v capabilities).
const PREHLIADAC: &str = "kurz";

/// Súbory, ktoré sa práve sťahujú v prehliadači kurzov (kam sa ukladajú).
static CIELE: std::sync::Mutex<Vec<std::path::PathBuf>> = std::sync::Mutex::new(Vec::new());

/// Natívne dialógy a schránka okna aplikácie.
struct Okno {
    app: tauri::AppHandle,
}

impl Okno {
    /// Natívny dialóg okna na výber súborov alebo priečinka.
    fn vyber_suborov(&self, v: &prostredie::Vyber, priecinky: bool, zaciatok: &str) -> Vec<String> {
        let mut d = self.app.dialog().file();
        if Path::new(zaciatok).is_dir() {
            d = d.set_directory(zaciatok);
        }
        if let Some(w) = self.app.get_webview_window("main") {
            d = d.set_parent(&w);
        }
        let cesty: Vec<_> = if priecinky {
            d.set_title(v.nadpis_priecinka)
                .blocking_pick_folder()
                .into_iter()
                .collect()
        } else {
            let mut d = d.set_title(v.nadpis_suborov);
            if !v.pripony.is_empty() {
                d = d.add_filter(v.filter, v.pripony);
            }
            if v.viac {
                d.blocking_pick_files().unwrap_or_default()
            } else {
                d.blocking_pick_file().into_iter().collect()
            }
        };
        cesty
            .into_iter()
            .filter_map(|p| p.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned())
            .collect()
    }
}

impl Prostredie for Okno {
    fn ukonci(&self) {
        // zavrie okná; pri udalosti Exit sa uloží front (pokračuje sa po spustení)
        self.app.exit(0);
    }

    fn vyber_priecinok(&self, zaciatok: &str) -> String {
        let mut d = self
            .app
            .dialog()
            .file()
            .set_title("Kam ukladať stiahnuté súbory");
        if Path::new(zaciatok).is_dir() {
            d = d.set_directory(zaciatok);
        }
        if let Some(w) = self.app.get_webview_window("main") {
            d = d.set_parent(&w);
        }
        d.blocking_pick_folder()
            .and_then(|p| p.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    fn vyber_priecinok_konverzie(&self, zaciatok: &str) -> String {
        let mut d = self.app.dialog().file().set_title("Kam ukladať konverzie");
        if Path::new(zaciatok).is_dir() {
            d = d.set_directory(zaciatok);
        }
        if let Some(w) = self.app.get_webview_window("main") {
            d = d.set_parent(&w);
        }
        d.blocking_pick_folder()
            .and_then(|p| p.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    fn vyber_na_konverziu(&self, priecinky: bool, zaciatok: &str) -> Vec<String> {
        self.vyber_suborov(&prostredie::VYBER_VIDEA, priecinky, zaciatok)
    }

    fn vyber_zvuk(&self, priecinky: bool, zaciatok: &str) -> Vec<String> {
        self.vyber_suborov(&prostredie::VYBER_ZVUKU, priecinky, zaciatok)
    }

    fn vyber_na_preklad(&self, priecinky: bool, zaciatok: &str) -> Vec<String> {
        self.vyber_suborov(&prostredie::VYBER_NA_PREKLAD, priecinky, zaciatok)
    }

    fn vyber_na_disk(&self, druh: &str, zaciatok: &str) -> Vec<String> {
        let (v, priecinky) = prostredie::vyber_napalovania(druh);
        self.vyber_suborov(v, priecinky, zaciatok)
    }

    fn vyber_obrazok(&self, zaciatok: &str) -> String {
        self.vyber_suborov(&prostredie::VYBER_OBALU, false, zaciatok)
            .into_iter()
            .next()
            .unwrap_or_default()
    }

    fn vyber_video(&self, zaciatok: &str) -> String {
        let mut d = self
            .app
            .dialog()
            .file()
            .set_title("Vyber stiahnuté video")
            .add_filter("Video", &["mkv", "mp4", "webm", "mov", "m4v"]);
        if Path::new(zaciatok).is_dir() {
            d = d.set_directory(zaciatok);
        }
        if let Some(w) = self.app.get_webview_window("main") {
            d = d.set_parent(&w);
        }
        d.blocking_pick_file()
            .and_then(|p| p.into_path().ok())
            .map(|p| p.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    fn schranka(&self) -> String {
        self.app.clipboard().read_text().unwrap_or_default()
    }

    fn otvor(&self, priecinok: &Path, oznac: Option<&Path>) {
        Systemove.otvor(priecinok, oznac);
    }

    fn sleduje_schranku(&self) -> bool {
        true
    }

    fn zmena_schranky(&self) -> Option<u64> {
        #[cfg(windows)]
        {
            #[link(name = "user32")]
            extern "system" {
                fn GetClipboardSequenceNumber() -> u32;
            }
            // SAFETY: funkcia nemá parametre ani vedľajšie účinky, len vráti číslo zmeny schránky
            Some(unsafe { GetClipboardSequenceNumber() } as u64)
        }
        #[cfg(not(windows))]
        None
    }

    fn oznam(&self, nadpis: &str, text: &str) {
        self.oznam_so_strankou(nadpis, text, "");
    }

    fn oznam_so_strankou(&self, nadpis: &str, text: &str, stranka: &str) {
        // keď je Kometa vpredu, stačí jej vlastný zoznam – oznámenie len v pozadí
        let vpredu = self
            .app
            .get_webview_window("main")
            .and_then(|w| w.is_focused().ok())
            .unwrap_or(false);
        if !vpredu {
            let mut o = self.app.notification().builder().title(nadpis).body(text);
            if !stranka.is_empty() {
                // po kliknutí sa okno ukáže na tejto karte (pozri `klik_na_oznamenie`)
                o = o.extra("stranka", stranka);
            }
            let _ = o.show();
        }
    }

    fn ma_prehliadac(&self) -> bool {
        true
    }

    fn prehliadac_otvor(&self, url: &str) -> Result<(), String> {
        let u: tauri::Url = url.parse().map_err(|_| "Neplatná adresa.".to_string())?;
        if let Some(w) = self.app.get_webview_window(PREHLIADAC) {
            w.navigate(u).map_err(|e| e.to_string())?;
            let _ = w.unminimize();
            let _ = w.set_focus();
            return Ok(());
        }
        let app = self.app.clone();
        WebviewWindowBuilder::new(&self.app, PREHLIADAC, WebviewUrl::External(u))
            .title("Kometa – prehliadač kurzov")
            .inner_size(1200.0, 860.0)
            .min_inner_size(640.0, 480.0)
            // lišta ako v prehliadači: Späť, Dopredu, Obnoviť, adresa (bez prístupu ku Komete)
            .initialization_script(kurzy::LISTA_PREHLIADACA)
            // len bežné webové adresy (žiadne súbory ani vlastné schémy)
            .on_navigation(|u| matches!(u.scheme(), "http" | "https" | "about" | "blob" | "data"))
            // stiahnuté súbory (napr. ZIP z odkazu v materiáloch) idú do MATERIALY kurzu
            .on_download(move |_, udalost| {
                let Some(s) = app.try_state::<Sluzba>() else {
                    return true;
                };
                match udalost {
                    DownloadEvent::Requested { destination, .. } => {
                        *destination = s.ciel_z_prehliadaca(destination);
                        if let Ok(mut c) = CIELE.lock() {
                            c.push(destination.clone());
                        }
                    }
                    DownloadEvent::Finished { url, path, success } => {
                        // macOS cestu nepovie – vezme sa tá, ktorú sme určili (najstaršia čakajúca)
                        let cesta = path.or_else(|| {
                            CIELE
                                .lock()
                                .ok()
                                .and_then(|mut c| (!c.is_empty()).then(|| c.remove(0)))
                        });
                        if let Some(cesta) = cesta {
                            if let Ok(mut c) = CIELE.lock() {
                                c.retain(|x| x != &cesta);
                            }
                            s.stiahnute_z_prehliadaca(url.as_str(), &cesta, success);
                        }
                    }
                    _ => {}
                }
                true
            })
            .build()
            .map(|_| ())
            .map_err(|e| format!("Prehliadač sa nepodarilo otvoriť: {e}"))
    }

    fn prehliadac_stranka(&self) -> Option<(String, String)> {
        let w = self.app.get_webview_window(PREHLIADAC)?;
        Some((
            w.url().map(|u| u.to_string()).unwrap_or_default(),
            w.title().unwrap_or_default(),
        ))
    }

    fn prehliadac_skript(&self, js: &str) -> Result<String, String> {
        let w = self
            .app
            .get_webview_window(PREHLIADAC)
            .ok_or("Prehliadač kurzov nie je otvorený – otvor ho a prejdi na stránku kurzu.")?;
        let (tx, rx) = std::sync::mpsc::channel();
        w.eval_with_callback(js, move |vysledok| {
            let _ = tx.send(vysledok);
        })
        .map_err(|e| e.to_string())?;
        rx.recv_timeout(Duration::from_secs(15))
            .map_err(|_| "Stránka neodpovedá – počkaj, kým sa načíta, a skús znova.".to_string())
    }

    fn prehliadac_cookies(&self, url: &str) -> Vec<(String, String)> {
        let (Some(w), Ok(u)) = (
            self.app.get_webview_window(PREHLIADAC),
            url.parse::<tauri::Url>(),
        ) else {
            return vec![];
        };
        w.cookies_for_url(u)
            .unwrap_or_default()
            .into_iter()
            .map(|c| (url.to_string(), c.to_string()))
            .collect()
    }
}

/// Jediný príkaz okna: zavolá metódu služby a vráti `{"ok": …}`.
#[tauri::command]
async fn volaj(
    sluzba: tauri::State<'_, Sluzba>,
    metoda: String,
    args: Vec<Value>,
) -> Result<Value, ()> {
    let s = sluzba.inner().clone();
    Ok(s.volaj(&metoda, args).await)
}

/// Klik na oznámenie: Kometa sa ukáže vpredu a – ak oznámenie patrí ku karte (napr. odkaz zo
/// schránky) – prepne sa na ňu.
fn klik_na_oznamenie(app: &tauri::AppHandle, akcia: &tauri_plugin_notification::ActionPerformed) {
    if akcia.action_id() != "tap" {
        return;
    }
    let stranka = akcia
        .notification()
        .and_then(|o| o.extra().get("stranka"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if !stranka.is_empty() {
        if let Some(s) = app.try_state::<Sluzba>() {
            s.ukaz_stranku(stranka);
        }
    }
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
    }
}

fn main() {
    // sťahovania bežia na vlastnom runtime – nezávisle od okna
    let rt = Arc::new(
        tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .thread_name("kometa")
            .build()
            .expect("runtime"),
    );
    let rt2 = rt.clone();
    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            // druhé spustenie len ukáže už otvorené okno (jeden front, jeden zápis na disk)
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.unminimize();
                let _ = w.show();
                let _ = w.set_focus();
            }
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_notification::init())
        .on_window_event(|w, udalost| {
            // zatvorením hlavného okna sa zatvorí aj prehliadač kurzov (a aplikácia skončí)
            if w.label() == "main" {
                if let tauri::WindowEvent::Destroyed = udalost {
                    if let Some(k) = w.app_handle().get_webview_window(PREHLIADAC) {
                        let _ = k.close();
                    }
                }
            }
        })
        .setup(move |app| {
            let okno = Okno {
                app: app.handle().clone(),
            };
            app.manage(Sluzba::new(
                Box::new(okno),
                rt2.handle().clone(),
                "aplikacia",
                env!("CARGO_PKG_VERSION"),
            ));
            let h = app.handle().clone();
            let _ = app
                .notification()
                .on_action(move |akcia| klik_na_oznamenie(&h, akcia));
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![volaj])
        .build(tauri::generate_context!())
        .expect("Kometa sa nepodarilo spustiť");
    app.run(move |app, udalost| {
        if let RunEvent::Exit = udalost {
            // rozbehnuté sťahovania sa zastavia tak, aby pri ďalšom spustení pokračovali
            if let Some(s) = app.try_state::<Sluzba>() {
                let s = s.inner().clone();
                rt.block_on(s.zatvor());
            }
        }
    });
}
