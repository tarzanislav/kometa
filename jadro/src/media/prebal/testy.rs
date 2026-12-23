//! Skúšky na skutočných malých súboroch vyrobených Kometou aj FFmpeg; výsledok sa porovná aj
//! cez ffprobe (nezávislý čítač).

use super::*;
use crate::media::spajac::{spoj_s, Vstup};
use crate::media::{Kapitola, Obal, NS};
use serde_json::Value;
use std::path::PathBuf;
use std::process::Command;

const SRT: &str =
    "1\n00:00:00,300 --> 00:00:01,400\nпривет\n\n2\n00:00:01,600 --> 00:00:02,800\nкак дела\n";

struct Priecinok(PathBuf);

impl Drop for Priecinok {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn ff(d: &Path, args: &str, vystup: &str) -> bool {
    Command::new("ffmpeg")
        .current_dir(d)
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args.split_whitespace())
        .arg(vystup)
        .status()
        .is_ok_and(|s| s.success())
}

/// Priečinok so vstupmi; None = FFmpeg nie je (skúška sa preskočí).
fn priprav(meno: &str) -> Option<Priecinok> {
    let d = std::env::temp_dir().join(format!("kometa-prebal-{meno}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    let p = Priecinok(d);
    let d = &p.0;
    std::fs::write(d.join("ru.srt"), SRT).unwrap();
    std::fs::write(
        d.join("meta.txt"),
        ";FFMETADATA1\ntitle=Film z webu\nartist=Kanál\ncomment=https://example.org/v\n\
         description=Popis\npurl=https://example.org/v\nsynopsis=Dlhší popis\ndate=20240517\n\
         [CHAPTER]\nTIMEBASE=1/1000\nSTART=0\nEND=1500\ntitle=Prvá\n\
         [CHAPTER]\nTIMEBASE=1/1000\nSTART=1500\nEND=3000\ntitle=Druhá\n",
    )
    .unwrap();
    let ok = ff(
        d,
        "-f lavfi -i testsrc2=size=160x120:rate=25 -t 3 -c:v libx264 -bf 2 -g 25 -pix_fmt yuv420p",
        "v.mp4",
    ) && ff(d, "-f lavfi -i sine=frequency=300 -t 3 -c:a aac", "a.m4a")
        && ff(
            d,
            "-f lavfi -i sine=frequency=500 -t 3 -c:a libopus",
            "b.webm",
        )
        && ff(
            d,
            "-f lavfi -i color=c=orange:size=160x90 -frames:v 1",
            "o.jpg",
        );
    if !ok {
        eprintln!("FFmpeg nie je – skúšku preskakujem");
    }
    ok.then_some(p)
}

fn nova(jazyk: &str, znacka: Option<&str>, posun: i64) -> NovaStopa {
    let t = |od, do_, text: &str| Titulok {
        od: od + posun,
        do_: do_ + posun,
        text: text.into(),
    };
    NovaStopa {
        jazyk: jazyk.into(),
        nazov: format!("Titulky {jazyk}"),
        povodna: None,
        znacka: znacka.map(str::to_string),
        titulky: vec![t(300, 1400, "ahoj"), t(1600, 2800, "ako sa\nmáš")],
    }
}

/// Súbor, aký robí Kometa: všetky údaje, dva zvuky, dvoje titulky (druhé so značkou).
fn z_komety(d: &Path, ciel: &str) -> PathBuf {
    let v = |cesta: &str, druh: &str, jazyk: Option<&str>, povodny, znacka: Option<&str>| Vstup {
        cesta: d.join(cesta),
        druh: druh.into(),
        jazyk: jazyk.map(str::to_string),
        nazov: jazyk.map(|j| format!("Stopa {j}")),
        povodny,
        predvolena: false,
        znacka: znacka.map(str::to_string),
    };
    let k = |od, nazov: &str| Kapitola {
        od,
        nazov: nazov.into(),
    };
    let doplnky = Doplnky {
        titul: "Preložený názov".into(),
        povodny_titul: Some("Pôvodný názov".into()),
        autor: Some("Kanál".into()),
        datum: Some("2024-05-17".into()),
        zdroj: Some("https://example.org/skuska00001".into()),
        popis: Some("Dlhý popis. ".repeat(40).trim().into()),
        kapitoly: vec![k(0, "Úvod"), k(NS, "Druhá"), k(2 * NS, "Tretia")],
        obal: Obal::z_dat(std::fs::read(d.join("o.jpg")).unwrap()),
        trvanie: None,
    };
    let c = d.join(ciel);
    spoj_s(
        &[
            v("v.mp4", "video", None, None, None),
            v("a.m4a", "zvuk", Some("cs"), Some(false), None),
            v("b.webm", "zvuk", Some("ru"), Some(true), None),
            v("ru.srt", "titulky", Some("sk"), None, Some("{\"x\":1}")),
            v("ru.srt", "titulky", Some("ru"), Some(true), None),
        ],
        &c,
        &doplnky,
    )
    .unwrap();
    let o = citaj(&c).unwrap();
    assert_eq!(o.nepreniesie, Vec::<String>::new(), "{ciel}");
    assert_eq!(o.doplnky, doplnky, "{ciel}");
    let zvuky: Vec<_> = o.stopy[1..3]
        .iter()
        .map(|s| (s.jazyk.as_deref().map(crate::jazyk::iso639_1), s.povodna))
        .collect();
    assert_eq!(
        zvuky,
        [
            (Some("cs".into()), Some(false)),
            (Some("ru".into()), Some(true))
        ]
    );
    c
}

fn sonda(p: &Path) -> Value {
    let o = Command::new("ffprobe")
        .args(["-v", "warning", "-show_streams", "-show_chapters"])
        .args(["-show_format", "-count_packets", "-of", "json"])
        .arg(p)
        .output()
        .unwrap();
    let mut j: Value = serde_json::from_slice(&o.stdout).unwrap();
    for k in j["chapters"].as_array_mut().unwrap() {
        k.as_object_mut().unwrap().remove("id");
    }
    // hlásenia ffprobe bez adries v pamäti a čísla stopy („[mjpeg @ 0x…] …“) – nové nesmú pribudnúť
    j["hlasenia"] = String::from_utf8_lossy(&o.stderr)
        .lines()
        .map(|r| r.split_once("] ").map_or(r, |x| x.1))
        .map(|r| r.trim_end_matches(|c: char| c.is_ascii_digit()).to_string())
        .collect();
    j
}

/// Vzorky jednej stopy (časy, veľkosti a súčty), ako ich vidí FFmpeg.
fn vzorky(p: &Path, i: usize) -> Vec<String> {
    let o = Command::new("ffmpeg")
        .args(["-v", "error", "-copyts", "-i"])
        .arg(p)
        .args([
            "-map",
            &format!("0:{i}"),
            "-c",
            "copy",
            "-f",
            "framemd5",
            "-",
        ])
        .output()
        .unwrap();
    String::from_utf8_lossy(&o.stdout)
        .lines()
        .filter(|r| !r.starts_with('#'))
        .map(str::to_string)
        .collect()
}

/// Prebalí súbor a cez ffprobe overí, že pôvodné stopy sú rovnaké a na svojom mieste.
/// `ocakavane` = pre každú stopu výsledku index pôvodnej (None = nová).
fn prebal(z: &Path, meno: &str, zmeny: &Zmeny, ocakavane: &[Option<usize>]) -> PathBuf {
    let do_ = z.with_file_name(meno);
    zapis(z, &do_, zmeny, &|| false).unwrap_or_else(|e| panic!("{meno}: {e}"));
    let (a, b) = (sonda(z), sonda(&do_));
    assert_eq!(a["chapters"], b["chapters"], "{meno}: kapitoly");
    assert_eq!(a["format"]["tags"], b["format"]["tags"], "{meno}: údaje");
    assert_eq!(a["hlasenia"], b["hlasenia"], "{meno}: hlásenia");
    let cas = |j: &Value| {
        j["format"]["duration"]
            .as_str()
            .unwrap()
            .parse::<f64>()
            .unwrap()
    };
    assert!((cas(&a) - cas(&b)).abs() < 0.02, "{meno}: dĺžka");
    let (sa, sb) = (
        a["streams"].as_array().unwrap(),
        b["streams"].as_array().unwrap(),
    );
    assert_eq!(sb.len(), ocakavane.len(), "{meno}: počet stôp\n{b:#}");
    for (i, o) in ocakavane.iter().enumerate() {
        let Some(o) = o else {
            assert_eq!(sb[i]["codec_type"], "subtitle", "{meno}: {i}");
            continue;
        };
        let bez = |s: &Value, titulky: bool| {
            let mut s = s.clone();
            let m = s.as_object_mut().unwrap();
            // čísla stôp a odhad dátového toku sa meniť smú
            for k in ["index", "id", "bit_rate"] {
                m.remove(k);
            }
            if titulky {
                m["disposition"]["default"] = Value::Null;
            }
            s
        };
        let t = sa[*o]["codec_type"] == "subtitle";
        assert_eq!(bez(&sa[*o], t), bez(&sb[i], t), "{meno}: stopa {i}");
        let bez_cisla = |v: Vec<String>| -> Vec<String> {
            v.iter()
                .map(|r| r.split_once(',').unwrap().1.to_string())
                .collect()
        };
        if sa[*o]["disposition"]["attached_pic"] != 1 && sa[*o]["codec_type"] != "attachment" {
            let (x, y) = (vzorky(z, *o), vzorky(&do_, i));
            assert!(
                !x.is_empty() && bez_cisla(x) == bez_cisla(y),
                "{meno}: vzorky {i}"
            );
        }
    }
    do_
}

fn predvolene(p: &Path) -> Vec<i64> {
    sonda(p)["streams"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|s| s["codec_type"] == "subtitle")
        .map(|s| s["disposition"]["default"].as_i64().unwrap())
        .collect()
}

fn znacky(p: &Path) -> Vec<Option<String>> {
    crate::media::otvor(p)
        .unwrap()
        .stopy()
        .iter()
        .filter(|s| s.druh() == Druh::Titulky)
        .map(|s| s.znacka.clone())
        .collect()
}

/// Pridanie, výmena a ďalšia výmena v súboroch z Komety.
#[test]
fn subory_z_komety_bez_straty() {
    let Some(p) = priprav("kometa") else { return };
    let d = &p.0;
    for (pripona, zvysok) in [("mkv", vec![Some(5)]), ("mp4", vec![Some(5), Some(6)])] {
        let a = z_komety(d, &format!("k.{pripona}"));
        let z = |s: &[Option<usize>]| [s, &zvysok].concat();
        // v MP4 je za titulkami ešte kapitolová stopa, na konci obrázok
        let pridat = Zmeny {
            pridat: vec![nova("cs", Some("nová"), 0)],
            predvolene: Some(2),
            ..Default::default()
        };
        let povodne = [Some(0), Some(1), Some(2), Some(3), Some(4)];
        let b = prebal(
            &a,
            &format!("k2.{pripona}"),
            &pridat,
            &z(&[&povodne[..], &[None]].concat()),
        );
        assert_eq!(predvolene(&b), [0, 0, 1], "{pripona}");
        let x1 = Some("{\"x\":1}".to_string());
        assert_eq!(znacky(&b), [x1.clone(), None, Some("nová".into())]);
        // výmena druhých titulkov (pôvodne ruské) na tom istom mieste
        let zvysok2: Vec<_> = zvysok.iter().map(|x| x.map(|i: usize| i + 1)).collect();
        let vymena = Zmeny {
            vymeny: vec![(4, nova("en", None, 0))],
            predvolene: Some(0),
            ..Default::default()
        };
        let c = prebal(
            &b,
            &format!("k3.{pripona}"),
            &vymena,
            &[
                &[Some(0), Some(1), Some(2), Some(3), None, Some(5)][..],
                &zvysok2,
            ]
            .concat(),
        );
        assert_eq!(predvolene(&c), [1, 0, 0], "{pripona}");
        assert_eq!(znacky(&c), [x1.clone(), None, Some("nová".into())]);
        // a ešte raz: dve naraz, žiadne predvolené; veľkosť súboru výmenami nerastie
        let vymena = Zmeny {
            vymeny: vec![(5, nova("cs", Some("tretia"), 0)), (4, nova("en", None, 0))],
            ..Default::default()
        };
        let e = prebal(
            &c,
            &format!("k4.{pripona}"),
            &vymena,
            &[
                &[Some(0), Some(1), Some(2), Some(3), None, None][..],
                &zvysok2,
            ]
            .concat(),
        );
        assert_eq!(predvolene(&e), [0, 0, 0], "{pripona}");
        assert_eq!(znacky(&e), [x1, None, Some("tretia".into())]);
        let dlzka = |p: &Path| std::fs::metadata(p).unwrap().len() as i64;
        assert!((dlzka(&e) - dlzka(&c)).abs() < 300, "{pripona}: zvyšky");
    }
}

/// Súbory z FFmpeg (tak ich spája yt-dlp) vrátane značiek, ktoré Kometa sama nezapisuje.
#[test]
fn subory_z_ffmpeg_bez_straty() {
    let Some(p) = priprav("ffmpeg") else { return };
    let d = &p.0;
    let spolocne = "-i v.mp4 -i a.m4a -i b.webm -i ru.srt -i meta.txt";
    let mapa = "-map 0:v -map 1:a -map 2:a -map 3:s -map_metadata 4 -map_chapters 4 -c copy \
                -metadata:s:a:0 language=rus -metadata:s:a:1 language=eng -metadata:s:s:0 language=rus \
                -metadata:s:a:0 title=Zvuk";
    let pridat = Zmeny {
        pridat: vec![nova("cs", None, 0)],
        predvolene: Some(1),
        ..Default::default()
    };
    // MKV s obrázkom ako prílohou a živá nahrávka (zhluky bez dĺžky, bez Cues)
    assert!(ff(
        d,
        &format!("{spolocne} {mapa} -c:s srt -attach o.jpg -metadata:s:t mimetype=image/jpeg -metadata:s:t filename=cover.jpg"),
        "f.mkv"
    ));
    let b = prebal(
        &d.join("f.mkv"),
        "f2.mkv",
        &pridat,
        &[Some(0), Some(1), Some(2), Some(3), None, Some(4)],
    );
    assert_eq!(predvolene(&b), [0, 1]);
    let o = citaj(&b).unwrap();
    assert_eq!(o.doplnky.titul, "Film z webu");
    assert_eq!(o.doplnky.autor.as_deref(), Some("Kanál"));
    assert_eq!(o.doplnky.zdroj.as_deref(), Some("https://example.org/v"));
    assert_eq!(o.doplnky.kapitoly.len(), 2);
    assert!(o.doplnky.obal.is_some());
    assert!(ff(
        d,
        &format!("{spolocne} {mapa} -c:s srt -f matroska -live 1"),
        "zive.mkv"
    ));
    let z = d.join("zive.mkv");
    let ciel = d.join("zive2.mkv");
    zapis(&z, &ciel, &pridat, &|| false).unwrap();
    for i in 0..4 {
        assert_eq!(vzorky(&z, i), vzorky(&ciel, i), "živá nahrávka: stopa {i}");
    }
    // MP4 s obrázkom; hlavička na konci aj na začiatku
    for (meno, moov) in [("g", ""), ("h", "-movflags +faststart")] {
        assert!(ff(
            d,
            &format!("{spolocne} -i o.jpg {mapa} -map 5:v -disposition:v:1 attached_pic -c:s mov_text {moov}"),
            &format!("{meno}.mp4")
        ));
        let a = d.join(format!("{meno}.mp4"));
        let o = citaj(&a).unwrap();
        assert_eq!(o.nepreniesie, Vec::<String>::new());
        assert_eq!(o.doplnky.kapitoly[1].nazov, "Druhá");
        assert!(o.doplnky.obal.is_some());
        // FFmpeg: obraz, 2 zvuky, titulky, kapitolová stopa, obrázok
        prebal(
            &a,
            &format!("{meno}2.mp4"),
            &pridat,
            &[Some(0), Some(1), Some(2), Some(3), None, Some(4), Some(5)],
        );
    }
}

/// Titulky dlho po konci zhlukov, medzi nimi aj ďaleko za koncom zvuku.
#[test]
fn titulky_mimo_zhlukov() {
    let Some(p) = priprav("casy") else { return };
    let d = &p.0;
    assert!(ff(d, "-i a.m4a -c copy", "z.mka"));
    let mut n = nova("cs", None, 0);
    n.titulky.push(Titulok {
        od: 50_000,
        do_: 51_000,
        text: "neskoro".into(),
    });
    n.titulky.push(Titulok {
        od: 200_000,
        do_: 201_000,
        text: "ešte neskôr".into(),
    });
    let zmeny = Zmeny {
        pridat: vec![n],
        ..Default::default()
    };
    for m in ["z.mka", "a.m4a"] {
        let (z, ciel) = (d.join(m), d.join(format!("nove-{m}")));
        zapis(&z, &ciel, &zmeny, &|| false).unwrap();
        assert_eq!(vzorky(&z, 0), vzorky(&ciel, 0), "{m}");
        let j = sonda(&ciel);
        assert_eq!(j["streams"].as_array().unwrap().len(), 2, "{m}");
    }
}

/// Čo sa preniesť nedá, sa povie a nič sa nezapíše.
#[test]
fn nepreniesitelne_veci() {
    let Some(p) = priprav("nejde") else { return };
    let d = &p.0;
    std::fs::write(d.join("pismo.ttf"), b"\0\x01\0\0pismo").unwrap();
    let zmeny = Zmeny {
        pridat: vec![nova("cs", None, 0)],
        ..Default::default()
    };
    let skus = |meno: &str, dovod: &str| {
        let z = d.join(meno);
        let pred = std::fs::read(&z).unwrap();
        let o = citaj(&z).unwrap();
        assert!(
            o.nepreniesie.iter().any(|n| n.contains(dovod)),
            "{meno}: {:?}",
            o.nepreniesie
        );
        assert!(zapis(&z, &d.join("nic"), &zmeny, &|| false).is_err());
        assert!(!d.join("nic").exists());
        assert!(std::fs::read(&z).unwrap() == pred);
    };
    let pismo = "-attach pismo.ttf -metadata:s:t:0 mimetype=application/x-truetype-font";
    assert!(ff(
        d,
        &format!("-i v.mp4 -i a.m4a -c copy {pismo}"),
        "pismo.mkv"
    ));
    skus("pismo.mkv", "prílohy (pismo.ttf)");
    let obr = "-attach o.jpg -attach o.jpg -metadata:s:t mimetype=image/jpeg";
    assert!(ff(d, &format!("-i v.mp4 -c copy {obr}"), "dva.mkv"));
    skus("dva.mkv", "viac obrázkov");
    assert!(ff(
        d,
        "-i a.m4a -i ru.srt -map 0 -map 1 -c:a copy -c:s ass",
        "ass.mkv"
    ));
    skus("ass.mkv", "stopy, ktoré Kometa nepozná (1");
    assert!(ff(
        d,
        "-i v.mp4 -c copy -movflags frag_keyframe+empty_moov",
        "frag.mp4"
    ));
    skus("frag.mp4", "fragmentované");
    // useknuté súbory
    for m in ["k.mkv", "k.mp4"] {
        let a = z_komety(d, m);
        let b = std::fs::read(&a).unwrap();
        std::fs::write(d.join(format!("useknute-{m}")), &b[..b.len() - 5000]).unwrap();
        skus(&format!("useknute-{m}"), "neúplný");
    }
    // vnorené kapitoly a viac zoznamov: Chapters v súbore z Komety sa nahradia
    use crate::media::mkv::{prvok, text, uint, CHAPTERS};
    let k = |vnutro: &[u8]| {
        let t = [uint(0x73C4, 5), uint(0x91, 0), vnutro.to_vec()].concat();
        prvok(0xB6, &t)
    };
    let zobraz = prvok(0x80, &text(0x85, "Kapitola"));
    let vydanie = |t: &[u8]| prvok(0x45B9, t);
    for (telo, dovod) in [
        (vydanie(&k(&k(&zobraz))), "vnorené kapitoly"),
        (
            [vydanie(&k(&zobraz)), vydanie(&k(&zobraz))].concat(),
            "viac zoznamov kapitol",
        ),
    ] {
        assert!(ff(d, "-i v.mp4 -c copy", "kap.mkv"));
        let mut b = std::fs::read(d.join("kap.mkv")).unwrap();
        // kapitoly na koniec Segmentu a oprava jeho dĺžky (FFmpeg píše dĺžku na 8 bajtov)
        let i = b
            .windows(4)
            .position(|w| w == [0x18, 0x53, 0x80, 0x67])
            .unwrap()
            + 4;
        b.extend(prvok(CHAPTERS, &telo));
        let n = ((b.len() - i - 8) as u64) | 1 << 56;
        b[i..i + 8].copy_from_slice(&n.to_be_bytes());
        std::fs::write(d.join("kap.mkv"), b).unwrap();
        skus("kap.mkv", dovod);
    }
}

/// Kontrola nájde každý zmenený bajt vzoriek, hlavičiek stôp (aj nových), kapitol aj obrázka.
#[test]
fn kontrola_najde_poskodenie() {
    let Some(p) = priprav("kontrola") else { return };
    let d = &p.0;
    let zmeny = Zmeny {
        pridat: vec![nova("cs", Some("značka"), 0)],
        ..Default::default()
    };
    for m in ["k.mkv", "k.mp4", "koniec.mp4", "zaciatok.mp4"] {
        let a = if let Some(kde) = match m {
            "koniec.mp4" => Some(""),
            "zaciatok.mp4" => Some("-movflags +faststart"),
            _ => None,
        } {
            let s = "-i v.mp4 -i a.m4a -i ru.srt -map 0:v -map 1:a -map 2:s -c copy -c:s mov_text";
            assert!(ff(d, &format!("{s} {kde}"), m));
            d.join(m)
        } else {
            z_komety(d, m)
        };
        let ciel = d.join(format!("n-{m}"));
        zapis(&a, &ciel, &zmeny, &|| false).unwrap();
        let dobry = std::fs::read(&ciel).unwrap();
        // v MP4 každé miesto; v MKV je na začiatku hlavička EBML a výplň, na konci miesta na
        // pretáčanie, ktoré obsah nemenia
        let mkv = m.ends_with("mkv");
        let povodny = std::fs::read(&a).unwrap();
        let mut miesta: Vec<usize> = (0..dobry.len()).step_by(dobry.len() / 60 + 1).collect();
        if !mkv {
            // hlavička moov podrobne
            let moov = dobry.windows(4).position(|w| w == b"moov").unwrap();
            let dlzka = u32::from_be_bytes(dobry[moov - 4..moov].try_into().unwrap()) as usize;
            miesta.extend((moov - 4..moov - 4 + dlzka).step_by(13));
        }
        let mut skusene = 0;
        for i in miesta {
            if mkv
                && !(600..dobry.len() - 40)
                    .contains(&i)
                    .then(|| &dobry[i - 16..i + 16])
                    .is_some_and(|okno| povodny.windows(32).any(|w| w == okno))
            {
                continue;
            }
            skusene += 1;
            let mut zly = dobry.clone();
            zly[i] ^= 0x10;
            std::fs::write(&ciel, &zly).unwrap();
            let r = if mkv {
                mkv::porovnaj(&a, &ciel, &zmeny, &|| false)
            } else {
                mp4::porovnaj(&a, &ciel, &zmeny, &|| false)
            };
            assert!(r.is_err(), "{m}: zmena na {i} z {} prešla", dobry.len());
        }
        assert!(skusene > 30, "{m}: {skusene}");
        // useknutý výsledok (vypnutý počítač uprostred zápisu)
        std::fs::write(&ciel, &dobry[..dobry.len() - 100]).unwrap();
        assert!(if mkv {
            mkv::porovnaj(&a, &ciel, &zmeny, &|| false)
        } else {
            mp4::porovnaj(&a, &ciel, &zmeny, &|| false)
        }
        .is_err());
        // zrušenie
        assert!(matches!(
            zapis(&a, &ciel, &zmeny, &|| true),
            Err(Chyba::Pauza)
        ));
    }
}

/// Druhá kontrola (bežným čítačom) sama nájde zmenené vzorky aj nové titulky.
#[test]
fn nezavisla_kontrola_vzoriek() {
    let Some(p) = priprav("citac") else { return };
    let d = &p.0;
    let zmeny = Zmeny {
        vymeny: vec![(3, nova("cs", None, 0))],
        ..Default::default()
    };
    for m in ["k.mkv", "k.mp4"] {
        let mkv = m.ends_with("mkv");
        let a = z_komety(d, m);
        let ciel = d.join(format!("n-{m}"));
        zapis(&a, &ciel, &zmeny, &|| false).unwrap();
        let skontroluj = |z: &Zmeny| porovnaj_citacom(&a, &ciel, z, mkv, &|| false);
        skontroluj(&zmeny).unwrap();
        // iný text, iný čas a chýbajúci titulok
        for uprav in [
            |n: &mut NovaStopa| n.titulky[0].text.push('x'),
            |n: &mut NovaStopa| n.titulky[1].od += 5,
            |n: &mut NovaStopa| n.titulky.truncate(1),
        ] {
            let mut z = zmeny.clone();
            uprav(&mut z.vymeny[0].1);
            assert!(skontroluj(&z).is_err(), "{m}");
        }
        // zmenený bajt vo vzorke obrazu
        let mut c = crate::media::otvor(&ciel).unwrap();
        let vzorka = loop {
            let v = c.dalsia().unwrap().unwrap();
            if v.stopa == 0 && v.data.len() > 200 {
                break v.data;
            }
        };
        let mut b = std::fs::read(&ciel).unwrap();
        let i = b
            .windows(vzorka.len())
            .position(|w| w == vzorka)
            .expect("vzorka v súbore");
        b[i + 150] ^= 1;
        std::fs::write(&ciel, b).unwrap();
        assert!(skontroluj(&zmeny).is_err(), "{m}");
    }
}

/// Výmena nemení príznaky ostatných titulkov a nová stopa zdedí príznaky nahradenej; pri vložení
/// ostanú vynútené titulky, ako boli.
#[test]
fn priznaky_stop_ostanu() {
    let Some(p) = priprav("priznaky") else { return };
    let d = &p.0;
    let s = "-i v.mp4 -i ru.srt -map 0:v -map 1 -map 1 -map 1 -c:v copy";
    for (m, kodek) in [("p.mkv", "srt"), ("p.mp4", "mov_text")] {
        assert!(ff(
            d,
            &format!(
                "{s} -c:s {kodek} -disposition:s:0 default+forced -disposition:s:1 default \
                 -disposition:s:2 0"
            ),
            m
        ));
        let a = d.join(m);
        let priznaky = |p: &Path| -> Vec<(bool, bool)> {
            citaj(p).unwrap().stopy[1..]
                .iter()
                .map(|s| (s.predvolena, s.vynutena))
                .collect()
        };
        let pred = priznaky(&a);
        assert!(pred[0].1 && !pred[1].1, "{m}: {pred:?}");
        let c = d.join(format!("v-{m}"));
        for i in 1..=3 {
            let vymena = Zmeny {
                vymeny: vec![(i, nova("cs", None, 0))],
                ponechat_priznaky: true,
                ..Default::default()
            };
            zapis(&a, &c, &vymena, &|| false).unwrap();
            assert_eq!(priznaky(&c), pred, "{m}: výmena stopy {i}");
        }
        let vloz = Zmeny {
            pridat: vec![nova("cs", None, 0)],
            predvolene: Some(3),
            ..Default::default()
        };
        zapis(&a, &c, &vloz, &|| false).unwrap();
        assert_eq!(
            priznaky(&c),
            [pred[0], (false, false), (false, false), (true, false)],
            "{m}: vloženie"
        );
    }
}

/// MP4, kde `ftyp` nie je prvý, sa neprebaľuje (poradie častí by sa zmenilo).
#[test]
fn ftyp_nie_je_prvy() {
    let Some(p) = priprav("ftyp") else { return };
    let d = &p.0;
    let b = std::fs::read(d.join("a.m4a")).unwrap();
    let volno = [&16u32.to_be_bytes()[..], b"free", &[0; 8]].concat();
    // ofsety vzoriek po posune neplatia, ale rozhoduje sa už podľa poradia častí
    std::fs::write(d.join("f.m4a"), [volno, b].concat()).unwrap();
    let o = citaj(&d.join("f.m4a")).unwrap();
    assert!(
        o.nepreniesie.iter().any(|n| n.contains("ftyp")),
        "{:?}",
        o.nepreniesie
    );
}
