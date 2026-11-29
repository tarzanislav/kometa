//! Klik na oznámenie (napr. „Kometa – zo schránky“): aplikácia zavolá `ukaz_stranku` a okno sa pri
//! najbližšom stave prepne na kartu – len raz, potom už stav kartu nežiada.

use kometa_jadro::sluzba::prostredie::Systemove;
use kometa_jadro::sluzba::Sluzba;
use serde_json::{json, Value};

#[test]
fn klik_na_oznamenie_prepne_kartu_raz() {
    let d = std::env::temp_dir().join(format!("kometa-oznamenie-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    // SAFETY: test je v tomto súbore jediný, premenné sa nastavia pred spustením služby
    unsafe {
        std::env::set_var("KOMETA_PRIECINOK", &d);
        std::env::set_var("KOMETA_BEZ_TREZORU", "1");
        std::env::set_var("KOMETA_POMOCNICI", "nie");
    }
    let rt = tokio::runtime::Runtime::new().unwrap();
    let s = Sluzba::new(
        Box::new(Systemove),
        rt.handle().clone(),
        "aplikacia",
        "skuska",
    );
    let stav = || -> Value {
        let r = rt.block_on(s.volaj("stav", vec![]));
        assert_eq!(r["ok"], true, "{r}");
        r["data"].clone()
    };
    assert_eq!(stav()["ukaz_stranku"], Value::Null);
    s.ukaz_stranku("schranka");
    assert_eq!(stav()["ukaz_stranku"], json!("schranka"));
    // okno kartu už prepolo – ďalší stav ju nežiada
    assert_eq!(stav()["ukaz_stranku"], Value::Null);
    rt.block_on(s.zatvor());
    drop(s);
    let _ = std::fs::remove_dir_all(&d);
}
