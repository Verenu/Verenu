//! Names and icons of apps, asked for and answered over a real link.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use image::{Rgba, RgbaImage};

use super::badges::{Apps, Badges, Found};
use super::link_tests::{join, Device, A, B, C, CLEAN, RAW};
use crate::data::db;

/// The apps of a made-up device: ID, name and color.
#[derive(Clone, Default)]
struct Shelf { apps: Arc<Mutex<Vec<(&'static str, &'static str, Option<u8>)>>>, lookups: Arc<Mutex<Vec<String>>> }

impl Apps for Shelf {
    fn is_installed(&self, id: &str) -> bool { self.apps.lock().unwrap().iter().any(|app| app.0 == id) }
    fn find(&self, id: &str) -> Found {
        self.lookups.lock().unwrap().push(id.into());
        match self.apps.lock().unwrap().iter().find(|app| app.0 == id) {
            Some((_, name, color)) => Found::App { name: (*name).into(), icon: color.map(|color| RgbaImage::from_pixel(96, 96, Rgba([color, 90, 30, 255]))) },
            None => Found::Missing,
        }
    }
}

struct Party { device: Device, badges: Arc<Badges>, shelf: Shelf, dir: std::path::PathBuf }

impl Drop for Party { fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.dir); } }

impl Party {
    fn new(uuid: &'static str, apps: &[(&'static str, &'static str, Option<u8>)]) -> Self {
        let mut device = Device::new(uuid);
        let shelf = Shelf::default();
        shelf.apps.lock().unwrap().extend(apps);
        let dir = std::env::temp_dir().join(format!("verenu-badge-link-{}", uuid::Uuid::new_v4()));
        let changed = device.changed.clone();
        let badges = Arc::new(Badges::new(dir.clone(), shelf.clone(), move || changed.send_modify(|count| *count += 1), || {}));
        Arc::get_mut(&mut device.host).unwrap().set_badges(badges.clone());
        Self { device, badges, shelf, dir }
    }

    fn dictate(&self, app: &str) {
        let used = "groq/whisper-large-v3-turbo";
        db::insert_transcription_with_metrics(&self.device.db, RAW, CLEAN, 0, 6200, used, Some(app), None, None, Some((0, 0))).unwrap();
        self.device.poke();
    }

    async fn learns(&self, id: &str, name: &str) {
        let started = std::time::Instant::now();
        while self.badges.names().get(id).map(String::as_str) != Some(name) {
            assert!(started.elapsed() < Duration::from_secs(10), "{id} did not arrive");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }

    fn color(&self, id: &str) -> Option<u8> {
        let png = self.badges.show(id)?;
        Some(image::load_from_memory_with_format(&png, image::ImageFormat::Png).unwrap().into_rgba8().get_pixel(24, 24)[0])
    }
}

async fn pause() { tokio::time::sleep(Duration::from_millis(250)).await; }

#[tokio::test]
async fn a_new_dictation_brings_the_name_and_icon_in_both_directions() {
    let phone = Party::new(A, &[("com.example.clips", "Clips", Some(200)), ("both", "Both", Some(1))]);
    let desk = Party::new(B, &[("cad.exe", "Cad", Some(40)), ("both", "Both", Some(1))]);
    phone.device.pair(&desk.device);
    let link = join(&phone.device, &desk.device);
    link.flush().await;
    phone.dictate("com.example.clips");
    desk.dictate("cad.exe");
    desk.learns("com.example.clips", "Clips").await;
    phone.learns("cad.exe", "Cad").await;
    assert_eq!((desk.color("com.example.clips"), phone.color("cad.exe")), (Some(200), Some(40)));
    // Once is enough, and what both have is never looked up.
    for _ in 0..3 { phone.dictate("com.example.clips"); phone.dictate("both"); desk.dictate("cad.exe"); }
    pause().await;
    link.flush().await;
    assert_eq!(*phone.shelf.lookups.lock().unwrap(), ["com.example.clips"]);
    assert_eq!(*desk.shelf.lookups.lock().unwrap(), ["cad.exe"]);
    assert_eq!(phone.device.contents(), desk.device.contents());
    link.close().await;
}

#[tokio::test]
async fn a_dictation_costs_the_same_as_without_names_and_icons() {
    let mut costs = Vec::new();
    for exchanges in [false, true] {
        let (mut phone, mut desk) = (Party::new(A, &[("known", "Known", Some(3)), ("new", "New", Some(9))]), Party::new(B, &[("known", "Known", Some(3))]));
        if !exchanges { for party in [&mut phone, &mut desk] { Arc::get_mut(&mut party.device.host).unwrap().clear_badges(); } }
        phone.device.pair(&desk.device);
        let link = join(&phone.device, &desk.device);
        link.flush().await;
        let mut cost = Vec::new();
        for app in ["known", "known", "new", "known", "new"] {
            let before = link.total();
            phone.dictate(app);
            pause().await;
            cost.push(link.total() - before);
        }
        link.close().await;
        costs.push(cost);
    }
    eprintln!("without {:?}, with {:?}", costs[0], costs[1]);
    // The times and identifiers differ between runs, which moves a message by a byte or so.
    // `link::format` compares the exact bytes.
    assert!((1..400).contains(&(costs[1][2] - costs[0][2])), "a plain icon is small");
    for index in [0, 1, 3, 4] { assert!(costs[0][index].abs_diff(costs[1][index]) <= 1, "{costs:?}"); }
}

#[tokio::test]
async fn old_history_is_asked_about_only_when_somebody_looks() {
    let phone = Party::new(A, &[("one", "One", Some(1)), ("two", "Two", Some(2))]);
    let desk = Party::new(B, &[]);
    for _ in 0..20 { phone.dictate("one"); phone.dictate("two"); }
    phone.device.pair(&desk.device);
    let link = join(&phone.device, &desk.device);
    link.flush().await;
    pause().await;
    assert!(phone.shelf.lookups.lock().unwrap().is_empty());
    assert_eq!(desk.color("two"), None);
    desk.learns("two", "Two").await;
    pause().await;
    assert_eq!(*phone.shelf.lookups.lock().unwrap(), ["two"]);
    link.close().await;
}

#[tokio::test]
async fn an_older_device_is_never_asked_and_keeps_syncing() {
    let mut phone = Party::new(A, &[("one", "One", Some(1))]);
    Arc::get_mut(&mut phone.device.host).unwrap().set_data_versions((1, 1));
    Arc::get_mut(&mut phone.device.host).unwrap().clear_badges();
    let desk = Party::new(B, &[]);
    phone.device.pair(&desk.device);
    let link = join(&phone.device, &desk.device);
    link.flush().await;
    phone.dictate("one");
    pause().await;
    let before = link.total();
    assert_eq!(desk.color("one"), None);
    pause().await;
    assert_eq!(link.total(), before, "an older device was asked");
    desk.dictate("other");
    link.flush().await;
    assert_eq!(phone.device.contents(), desk.device.contents());
    link.close().await;
}

#[tokio::test]
async fn an_app_without_an_icon_still_gets_its_name_and_a_missing_one_is_asked_once() {
    let phone = Party::new(A, &[("plain", "Plain", None)]);
    let desk = Party::new(B, &[]);
    phone.device.pair(&desk.device);
    let link = join(&phone.device, &desk.device);
    link.flush().await;
    phone.dictate("plain");
    phone.dictate("removed");
    desk.learns("plain", "Plain").await;
    pause().await;
    for _ in 0..3 { assert_eq!((desk.color("plain"), desk.color("removed")), (None, None)); }
    pause().await;
    let mut lookups = phone.shelf.lookups.lock().unwrap().clone();
    lookups.sort();
    assert_eq!(lookups, ["plain", "removed"]);
    link.close().await;
}

#[tokio::test]
async fn two_apps_with_the_same_name_keep_their_own_icons() {
    let phone = Party::new(A, &[("org.first.notes", "Notes", Some(10)), ("org.second.notes", "Notes", Some(220))]);
    let desk = Party::new(B, &[("notes.exe", "Notes", Some(99))]);
    phone.device.pair(&desk.device);
    let link = join(&phone.device, &desk.device);
    link.flush().await;
    phone.dictate("org.first.notes");
    phone.dictate("org.second.notes");
    desk.learns("org.first.notes", "Notes").await;
    desk.learns("org.second.notes", "Notes").await;
    assert_eq!((desk.color("org.first.notes"), desk.color("org.second.notes"), desk.color("notes.exe")), (Some(10), Some(220), None));
    link.close().await;
}

#[tokio::test]
async fn a_device_in_the_middle_passes_on_what_it_heard() {
    let (phone, desk, laptop) = (Party::new(A, &[("one", "One", Some(77))]), Party::new(B, &[]), Party::new(C, &[]));
    phone.device.pair(&desk.device);
    desk.device.pair(&laptop.device);
    let first = join(&phone.device, &desk.device);
    first.flush().await;
    phone.dictate("one");
    desk.learns("one", "One").await;
    first.close().await;
    let second = join(&desk.device, &laptop.device);
    second.flush().await;
    assert_eq!(laptop.color("one"), None);
    laptop.learns("one", "One").await;
    assert_eq!(laptop.color("one"), Some(77));
    second.close().await;
}
