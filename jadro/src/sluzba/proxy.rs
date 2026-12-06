//! Miestny proxy pre yt-dlp: všetko, čo stiahne yt-dlp (aj FFmpeg, ktorý yt-dlp spúšťa), prejde
//! cez spoločný strop Komety a šetrnú brzdu položky – zmena stropu tak platí hneď, aj počas
//! sťahovania, bez reštartu yt-dlp (jeho `--limit-rate` sa za behu zmeniť nedá).
//!
//! - Počúva len na 127.0.0.1; každá položka má vlastné meno a spoločné náhodné heslo
//!   (`http://meno:heslo@127.0.0.1:port`), bez nich proxy odmietne (407).
//! - HTTPS sa len preposiela tunelom CONNECT – nič sa nedešifruje ani nemení.
//! - Obyčajné HTTP: požiadavka sa pošle ďalej s `Connection: close`.

use crate::brzda::{self, Brzda};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

/// Najdlhšia hlavička požiadavky.
const NAJVIAC_HLAVICKA: usize = 32 * 1024;

pub struct Proxy {
    port: u16,
    heslo: String,
    /// meno položky → jej šetrná brzda
    ulohy: Mutex<HashMap<String, Option<Arc<Brzda>>>>,
}

/// Prístup jednej položky k proxy; po skončení sa meno zruší.
pub struct Pristup {
    proxy: Arc<Proxy>,
    meno: String,
    /// adresa pre `yt-dlp --proxy`
    pub adresa: String,
}

impl Drop for Pristup {
    fn drop(&mut self) {
        self.proxy.ulohy.lock().unwrap().remove(&self.meno);
    }
}

fn nahodne_hex(bajtov: usize) -> String {
    let mut b = vec![0u8; bajtov];
    getrandom::getrandom(&mut b).expect("generátor náhodných čísel systému");
    b.iter().map(|x| format!("{x:02x}")).collect()
}

static GLOBALNY: tokio::sync::OnceCell<Option<Arc<Proxy>>> = tokio::sync::OnceCell::const_new();

/// Proxy celej Komety (spustí sa pri prvom použití). `None`, ak sa nedá spustiť.
pub async fn globalny() -> Option<Arc<Proxy>> {
    GLOBALNY
        .get_or_init(|| async { Proxy::spusti().await.ok() })
        .await
        .clone()
}

/// Má sa yt-dlp pustiť cez proxy? Nie, keď systém používa vlastný proxy (premenné prostredia –
/// yt-dlp by ho inak obišiel) alebo keď ho vypne `KOMETA_YTDLP_PROXY=nie`.
pub fn pouzit_pre_ytdlp() -> bool {
    if std::env::var("KOMETA_YTDLP_PROXY").is_ok_and(|x| x == "nie") {
        return false;
    }
    ![
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "ALL_PROXY",
        "http_proxy",
        "https_proxy",
        "all_proxy",
    ]
    .iter()
    .any(|k| std::env::var(k).is_ok_and(|x| !x.trim().is_empty()))
}

impl Proxy {
    /// Spustí proxy na voľnom porte 127.0.0.1.
    pub async fn spusti() -> std::io::Result<Arc<Proxy>> {
        let l = TcpListener::bind(("127.0.0.1", 0)).await?;
        let p = Arc::new(Proxy {
            port: l.local_addr()?.port(),
            heslo: nahodne_hex(16),
            ulohy: Mutex::new(HashMap::new()),
        });
        let p2 = p.clone();
        tokio::spawn(async move {
            loop {
                match l.accept().await {
                    Ok((s, _)) => {
                        let p = p2.clone();
                        tokio::spawn(async move {
                            let _ = obsluz(p, s).await;
                        });
                    }
                    Err(_) => tokio::time::sleep(Duration::from_millis(100)).await,
                }
            }
        });
        Ok(p)
    }

    /// Prístup pre jednu položku (s jej šetrnou brzdou).
    pub fn pristup(self: &Arc<Self>, brzda: Option<Arc<Brzda>>) -> Pristup {
        let meno = format!("k{}", nahodne_hex(6));
        self.ulohy.lock().unwrap().insert(meno.clone(), brzda);
        Pristup {
            proxy: self.clone(),
            adresa: format!("http://{meno}:{}@127.0.0.1:{}", self.heslo, self.port),
            meno,
        }
    }

    /// Meno a heslo z hlavičky `Proxy-Authorization: Basic …` → brzda položky.
    fn over(&self, hlavicky: &[(String, String)]) -> Option<Option<Arc<Brzda>>> {
        let h = hlavicky
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case("proxy-authorization"))?;
        let (druh, data) = h.1.trim().split_once(' ')?;
        if !druh.eq_ignore_ascii_case("basic") {
            return None;
        }
        let t = String::from_utf8(z_base64(data.trim())?).ok()?;
        let (meno, heslo) = t.split_once(':')?;
        if !rovnake(heslo.as_bytes(), self.heslo.as_bytes()) {
            return None;
        }
        self.ulohy.lock().unwrap().get(meno).cloned()
    }
}

/// Porovnanie bez skratky (heslo sa nedá uhádnuť podľa času odpovede).
fn rovnake(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |r, (x, y)| r | (x ^ y)) == 0
}

/// Base64 (štandardná abeceda, s doplnením aj bez neho).
fn z_base64(t: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(t.len() * 3 / 4);
    let (mut buf, mut bity) = (0u32, 0u32);
    for c in t.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            b'=' => break,
            _ => return None,
        } as u32;
        buf = (buf << 6) | v;
        bity += 6;
        if bity >= 8 {
            bity -= 8;
            out.push((buf >> bity) as u8);
            buf &= (1 << bity) - 1;
        }
    }
    Some(out)
}

async fn odpovedz(s: &mut TcpStream, kod: &str, hlavicky: &str) {
    let _ = s
        .write_all(
            format!("HTTP/1.1 {kod}\r\n{hlavicky}Content-Length: 0\r\nConnection: close\r\n\r\n")
                .as_bytes(),
        )
        .await;
    let _ = s.shutdown().await;
}

/// Hostiteľ a port z „host:port“ (aj „[::1]:443“).
fn host_port(t: &str, predvoleny: u16) -> Option<(String, u16)> {
    if let Some(zvysok) = t.strip_prefix('[') {
        let (h, za) = zvysok.split_once(']')?;
        let port = match za.strip_prefix(':') {
            Some(p) => p.parse().ok()?,
            None => predvoleny,
        };
        return Some((h.to_string(), port));
    }
    match t.rsplit_once(':') {
        Some((h, p)) => Some((h.to_string(), p.parse().ok()?)),
        None => Some((t.to_string(), predvoleny)),
    }
    .filter(|(h, _)| !h.is_empty())
}

async fn pripoj(host: &str, port: u16) -> std::io::Result<TcpStream> {
    let s = tokio::time::timeout(Duration::from_secs(20), TcpStream::connect((host, port)))
        .await
        .map_err(|_| {
            std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                "pripojenie trvá priveľmi dlho",
            )
        })??;
    let _ = s.set_nodelay(true);
    Ok(s)
}

async fn obsluz(p: Arc<Proxy>, mut klient: TcpStream) -> std::io::Result<()> {
    let _ = klient.set_nodelay(true);
    // hlavička požiadavky
    let mut buf = Vec::with_capacity(4096);
    let mut kus = [0u8; 4096];
    let koniec = loop {
        let n = tokio::time::timeout(Duration::from_secs(30), klient.read(&mut kus))
            .await
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "bez požiadavky"))??;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&kus[..n]);
        if let Some(i) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
        if buf.len() > NAJVIAC_HLAVICKA {
            odpovedz(&mut klient, "431 Request Header Fields Too Large", "").await;
            return Ok(());
        }
    };
    let hlava = String::from_utf8_lossy(&buf[..koniec]).into_owned();
    let zvysok = buf[koniec..].to_vec();
    let mut riadky = hlava.split("\r\n");
    let prvy: Vec<&str> = riadky.next().unwrap_or("").split_whitespace().collect();
    let [metoda, ciel, verzia] = prvy[..] else {
        odpovedz(&mut klient, "400 Bad Request", "").await;
        return Ok(());
    };
    let hlavicky: Vec<(String, String)> = riadky
        .filter_map(|r| r.split_once(':'))
        .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
        .collect();
    let Some(brzda) = p.over(&hlavicky) else {
        odpovedz(
            &mut klient,
            "407 Proxy Authentication Required",
            "Proxy-Authenticate: Basic realm=\"Kometa\"\r\n",
        )
        .await;
        return Ok(());
    };
    if metoda.eq_ignore_ascii_case("CONNECT") {
        let Some((host, port)) = host_port(ciel, 443) else {
            odpovedz(&mut klient, "400 Bad Request", "").await;
            return Ok(());
        };
        let mut server = match pripoj(&host, port).await {
            Ok(s) => s,
            Err(_) => {
                odpovedz(&mut klient, "502 Bad Gateway", "").await;
                return Ok(());
            }
        };
        klient
            .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
            .await?;
        if !zvysok.is_empty() {
            server.write_all(&zvysok).await?;
        }
        tunel(klient, server, brzda).await;
        return Ok(());
    }
    // obyčajné HTTP: „GET http://host/cesta HTTP/1.1“ → „GET /cesta HTTP/1.1“ na server
    let Some(u) = url::Url::parse(ciel).ok().filter(|u| u.scheme() == "http") else {
        odpovedz(&mut klient, "400 Bad Request", "").await;
        return Ok(());
    };
    let (Some(host), Some(port)) = (u.host_str(), u.port_or_known_default()) else {
        odpovedz(&mut klient, "400 Bad Request", "").await;
        return Ok(());
    };
    let host = host
        .trim_start_matches('[')
        .trim_end_matches(']')
        .to_string();
    let cesta = match u.query() {
        Some(q) => format!("{}?{q}", u.path()),
        None => u.path().to_string(),
    };
    let mut nova = format!("{metoda} {cesta} {verzia}\r\n");
    let mut ma_host = false;
    for (k, v) in &hlavicky {
        let k_ = k.to_ascii_lowercase();
        if matches!(
            k_.as_str(),
            "proxy-authorization" | "proxy-connection" | "connection" | "keep-alive"
        ) {
            continue;
        }
        ma_host |= k_ == "host";
        nova.push_str(&format!("{k}: {v}\r\n"));
    }
    if !ma_host {
        nova.push_str(&format!("Host: {}\r\n", u.authority()));
    }
    nova.push_str("Connection: close\r\n\r\n");
    let mut server = match pripoj(&host, port).await {
        Ok(s) => s,
        Err(_) => {
            odpovedz(&mut klient, "502 Bad Gateway", "").await;
            return Ok(());
        }
    };
    server.write_all(nova.as_bytes()).await?;
    if !zvysok.is_empty() {
        server.write_all(&zvysok).await?;
    }
    tunel(klient, server, brzda).await;
    Ok(())
}

/// Prepojí klienta so serverom; dáta zo servera idú cez brzdu (strop Komety, šetrná brzda).
async fn tunel(klient: TcpStream, server: TcpStream, b: Option<Arc<Brzda>>) {
    let (mut kr, mut kw) = klient.into_split();
    let (mut sr, mut sw) = server.into_split();
    let hore = async move {
        let _ = tokio::io::copy(&mut kr, &mut sw).await;
        let _ = sw.shutdown().await;
    };
    let dole = brzda::s_brzdou(b, async move {
        let mut buf = vec![0u8; 32 * 1024];
        loop {
            let n = match sr.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => n,
            };
            if kw.write_all(&buf[..n]).await.is_err() {
                break;
            }
            brzda::pockaj(n as u64).await;
        }
        let _ = kw.shutdown().await;
    });
    tokio::pin!(hore, dole);
    tokio::select! {
        // server skončil → koniec tunela
        _ = &mut dole => {}
        // klient už nič nepošle → ešte dobehne odpoveď servera
        _ = &mut hore => dole.await,
    }
}

#[cfg(test)]
mod skusky {
    use super::*;
    use std::time::Instant;

    fn do_base64(t: &[u8]) -> String {
        const A: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut s = String::new();
        for c in t.chunks(3) {
            let n = (c[0] as u32) << 16
                | (*c.get(1).unwrap_or(&0) as u32) << 8
                | *c.get(2).unwrap_or(&0) as u32;
            for i in 0..4 {
                if i <= c.len() {
                    s.push(A[(n >> (18 - 6 * i) & 63) as usize] as char);
                } else {
                    s.push('=');
                }
            }
        }
        s
    }

    #[test]
    fn base64_a_adresa() {
        for t in ["", "a", "ab", "abc", "kmeno:heslo123", "č:ž"] {
            assert_eq!(
                z_base64(&do_base64(t.as_bytes())).unwrap(),
                t.as_bytes(),
                "{t}"
            );
        }
        assert!(z_base64("a*b").is_none());
        assert_eq!(
            host_port("example.com:443", 1),
            Some(("example.com".into(), 443))
        );
        assert_eq!(host_port("[::1]:8080", 1), Some(("::1".into(), 8080)));
        assert_eq!(
            host_port("example.com", 80),
            Some(("example.com".into(), 80))
        );
        assert_eq!(host_port(":80", 80), None);
        assert!(rovnake(b"abc", b"abc") && !rovnake(b"abc", b"abd") && !rovnake(b"ab", b"abc"));
    }

    /// Server, ktorý na každé spojenie odpovie `data` (po prečítaní hlavičky) a zavrie.
    async fn server(data: Vec<u8>) -> u16 {
        let l = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
        let port = l.local_addr().unwrap().port();
        let data = Arc::new(data);
        tokio::spawn(async move {
            while let Ok((mut s, _)) = l.accept().await {
                let data = data.clone();
                tokio::spawn(async move {
                    let mut b = vec![0u8; 8192];
                    let mut prijate = Vec::new();
                    while !prijate.windows(4).any(|w| w == b"\r\n\r\n") {
                        match s.read(&mut b).await {
                            Ok(0) | Err(_) => return,
                            Ok(n) => prijate.extend_from_slice(&b[..n]),
                        }
                    }
                    let prvy = String::from_utf8_lossy(&prijate)
                        .lines()
                        .next()
                        .unwrap_or("")
                        .to_string();
                    let hlava = format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nX-Poziadavka: {prvy}\r\nConnection: close\r\n\r\n",
                        data.len()
                    );
                    let _ = s.write_all(hlava.as_bytes()).await;
                    let _ = s.write_all(&data).await;
                    let _ = s.shutdown().await;
                });
            }
        });
        port
    }

    async fn poziadaj(proxy_port: u16, poziadavka: String) -> Vec<u8> {
        let mut s = TcpStream::connect(("127.0.0.1", proxy_port)).await.unwrap();
        s.write_all(poziadavka.as_bytes()).await.unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).await.unwrap();
        out
    }

    #[tokio::test]
    async fn bez_hesla_odmietne() {
        let p = Proxy::spusti().await.unwrap();
        let _pr = p.pristup(None);
        let o = poziadaj(
            p.port,
            "CONNECT 127.0.0.1:9 HTTP/1.1\r\nHost: x\r\n\r\n".into(),
        )
        .await;
        assert!(String::from_utf8_lossy(&o).starts_with("HTTP/1.1 407"));
        let zle = do_base64(b"kneznamy:zle");
        let o = poziadaj(
            p.port,
            format!("CONNECT 127.0.0.1:9 HTTP/1.1\r\nProxy-Authorization: Basic {zle}\r\n\r\n"),
        )
        .await;
        assert!(String::from_utf8_lossy(&o).starts_with("HTTP/1.1 407"));
    }

    #[tokio::test]
    async fn http_aj_tunel_s_brzdou() {
        let data: Vec<u8> = (0..1_000_000u32).map(|i| (i % 251) as u8).collect();
        let port = server(data.clone()).await;
        let p = Proxy::spusti().await.unwrap();
        // šetrná brzda položky 512 kB/s: 1 MB zo servera prejde za ~1,9 s
        let pr = p.pristup(Some(Brzda::new(512 * 1024)));
        let (meno, heslo) = pr
            .adresa
            .trim_start_matches("http://")
            .split_once('@')
            .unwrap()
            .0
            .split_once(':')
            .unwrap();
        let auth = do_base64(format!("{meno}:{heslo}").as_bytes());
        // obyčajné HTTP: cesta bez hostiteľa, Connection: close
        let start = Instant::now();
        let o = poziadaj(
            p.port,
            format!(
                "GET http://127.0.0.1:{port}/subor?x=1 HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nProxy-Authorization: Basic {auth}\r\nConnection: keep-alive\r\n\r\n"
            ),
        )
        .await;
        let t = start.elapsed().as_secs_f64();
        let text = String::from_utf8_lossy(&o[..200.min(o.len())]).to_string();
        assert!(
            text.contains("X-Poziadavka: GET /subor?x=1 HTTP/1.1"),
            "{text}"
        );
        assert!(o.ends_with(&data[data.len() - 1000..]));
        assert!((0.9..3.0).contains(&t), "{t}");
        // tunel CONNECT: bajty prejdú bez zmeny
        let mut s = TcpStream::connect(("127.0.0.1", p.port)).await.unwrap();
        s.write_all(
            format!(
                "CONNECT 127.0.0.1:{port} HTTP/1.1\r\nProxy-Authorization: Basic {auth}\r\n\r\n"
            )
            .as_bytes(),
        )
        .await
        .unwrap();
        let mut b = vec![0u8; 39];
        s.read_exact(&mut b).await.unwrap();
        assert_eq!(&b, b"HTTP/1.1 200 Connection established\r\n\r\n");
        s.write_all(b"GET /tunel HTTP/1.1\r\n\r\n").await.unwrap();
        let mut out = Vec::new();
        s.read_to_end(&mut out).await.unwrap();
        assert!(String::from_utf8_lossy(&out[..120]).contains("X-Poziadavka: GET /tunel"));
        assert!(out.ends_with(&data[data.len() - 1000..]));
        // po skončení položky meno neplatí
        drop(pr);
        let o = poziadaj(
            p.port,
            format!(
                "CONNECT 127.0.0.1:{port} HTTP/1.1\r\nProxy-Authorization: Basic {auth}\r\n\r\n"
            ),
        )
        .await;
        assert!(String::from_utf8_lossy(&o).starts_with("HTTP/1.1 407"));
    }
}
