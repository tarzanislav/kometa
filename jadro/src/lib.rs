//! Kometa – vlastné jadro na sťahovanie.
//!
//! Vrstvy: `klient` (HTTP), `http` (súbory po úsekoch s pokračovaním),
//! `kusky` (zoznamy kúskov streamov), `hls`, `dash`, `media` (vlastné čítanie a zápis MKV/MP4),
//! `spajanie` (stopy do jedného súboru), `jazyk` (register jazykov) a `web` (skener stránok, Vimeo a ďalšie prehrávače).
//! Šifrovaný obsah (DRM, kľúče v streame) jadro zámerne nesťahuje.

/// Verzia vydania Komety (z `[workspace.package]` v Cargo.toml) – rovnaká v aplikácii aj v programe.
pub const VERZIA: &str = env!("CARGO_PKG_VERSION");

pub mod brzda;
pub mod chyba;
pub mod dash;
pub mod hls;
pub mod http;
pub mod jazyk;
pub mod klient;
pub mod kusky;
pub mod kvalita;
pub mod licencie;
pub mod media;
pub mod preklad;
pub mod rec;
mod skusky;
pub mod sluzba;
pub mod spajanie;
pub mod stream;
pub mod udalosti;
pub mod web;
