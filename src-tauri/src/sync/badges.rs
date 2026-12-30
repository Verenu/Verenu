//! Names and icons of apps that are only on another device.
//!
//! A dictation names its app by ID, such as `com.example.editor`, and nothing else. The ID is
//! what Contexts and icons are looked up by, so it stays the only thing a dictation carries. A
//! device that does not have the app asks another one for its name and icon, once, while
//! nothing else is being sent. The answer goes into one small file per app. Nothing is kept in
//! memory besides the few IDs that are being asked for.
//!
//! What arrives is not trusted. An icon is a list of colors and one color number per pixel, so
//! there is no image format to parse and no size to believe.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use image::{Rgba, RgbaImage};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;

/// Icons are drawn at 16 to 32 points. This stays sharp on most screens.
const SIDE: u32 = 48;
const PIXELS: usize = (SIDE * SIDE) as usize;
/// A whole answer, so that it fits into one packet with the frame around it.
pub const MAX_ANSWER: usize = 1170;
/// More than this is not read from the link at all.
pub const MAX_READ: usize = 16 << 10;
const MAX_NAME: usize = 96;
const MAX_ID: usize = 160;
/// Files on disk. Each takes one block, so all of them stay below about 1.5 MB.
const MAX_APPS: usize = 300;
/// IDs that are being asked for at once.
const MAX_WANTED: usize = 128;
/// How long a name and an icon count as current. Asking again costs a few bytes if they are.
const CURRENT_DAYS: i64 = 30;
/// How long to wait after an answer of "not now". Four times as long after each further one.
const LATER: Duration = Duration::from_secs(120);

/// What this device knows about an app of its own.
pub enum Found {
    App { name: String, icon: Option<RgbaImage> },
    Missing,
    /// It cannot be looked up at the moment. Only Android has to ask another process.
    #[cfg_attr(not(target_os = "android"), allow(dead_code))]
    Unsure,
}

/// The apps on this device. Both calls may take a while.
pub trait Apps: Send + Sync {
    fn is_installed(&self, id: &str) -> bool;
    fn find(&self, id: &str) -> Found;
}

/// A name and an icon as they travel and as they are kept.
#[derive(Debug, Clone, PartialEq)]
struct Badge { name: String, icon: Option<Icon> }

#[derive(Debug, Clone, PartialEq)]
struct Icon { colors: Vec<[u8; 4]>, pixels: Vec<u8> }

/// The first byte of an answer.
const UNKNOWN: u8 = 0;
const NOT_NOW: u8 = 1;
const SAME: u8 = 2;
const BADGE: u8 = 3;

/// Short text without anything that could change how the text around it looks.
fn clean_name(name: &str) -> Option<String> {
    let hidden = |letter: char| letter.is_control() || matches!(letter, '\u{61c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
    let mut name = name.chars().map(|letter| if letter.is_whitespace() { ' ' } else { letter }).filter(|letter| !hidden(*letter)).collect::<String>().trim().to_string();
    if name.len() > MAX_NAME { name.truncate(name.floor_char_boundary(MAX_NAME)); name.truncate(name.trim_end().len()); }
    (!name.is_empty()).then_some(name)
}

/// The form in which an ID is compared, or `None` if it cannot be one.
fn clean_id(id: &str) -> Option<String> {
    let id = id.trim().to_lowercase();
    (!id.is_empty() && id != "unknown" && id.len() <= MAX_ID && !id.starts_with("?::") && !id.chars().any(char::is_control)).then_some(id)
}

impl Badge {
    /// The answer with as many colors as fit into one packet.
    fn write(name: &str, icon: Option<&RgbaImage>) -> Option<Vec<u8>> {
        let name = clean_name(name)?;
        let fitted = icon.and_then(fit);
        for colors in [64, 48, 32, 24, 16, 8] {
            let badge = Self { name: name.clone(), icon: Some(fitted.as_ref().map(|pixels| reduce(pixels, colors))?) };
            let bytes = badge.bytes();
            if bytes.len() <= MAX_ANSWER { return Some(bytes); }
        }
        None
    }

    fn bytes(&self) -> Vec<u8> {
        let mut bytes = vec![BADGE, self.name.len() as u8];
        bytes.extend(self.name.as_bytes());
        let Some(icon) = &self.icon else { return bytes };
        // Only the first colors are see-through, so the others need no fourth byte.
        let clear = icon.colors.iter().take_while(|color| color[3] < 255).count();
        bytes.extend([icon.colors.len() as u8, clear as u8]);
        for color in &icon.colors { bytes.extend(&color[..3]); }
        bytes.extend(icon.colors[..clear].iter().map(|color| color[3]));
        let mut packer = flate2::write::DeflateEncoder::new(bytes, flate2::Compression::best());
        packer.write_all(&icon.pixels).and_then(|()| packer.finish()).expect("writing to memory")
    }

    /// Reads what another device sent. A damaged icon does not cost the name.
    fn read(bytes: &[u8]) -> Option<Self> {
        if bytes.len() > MAX_ANSWER { return None; }
        let (&length, rest) = bytes.strip_prefix(&[BADGE])?.split_first()?;
        let (name, icon) = rest.split_at_checked(length.into())?;
        Some(Self { name: clean_name(std::str::from_utf8(name).ok()?)?, icon: Icon::read(icon) })
    }
}

impl Icon {
    fn read(bytes: &[u8]) -> Option<Self> {
        let (&[count, clear], rest) = bytes.split_first_chunk::<2>()?;
        let (solid, rest) = rest.split_at_checked(usize::from(count) * 3)?;
        let (alpha, packed) = rest.split_at_checked(clear.into())?;
        if clear > count { return None; }
        let colors = solid.as_chunks::<3>().0.iter().enumerate().map(|(index, &[r, g, b])| [r, g, b, alpha.get(index).copied().unwrap_or(255)]).collect();
        let mut pixels = Vec::with_capacity(PIXELS + 1);
        flate2::read::DeflateDecoder::new(packed).take(PIXELS as u64 + 1).read_to_end(&mut pixels).ok()?;
        (pixels.len() == PIXELS && pixels.iter().all(|pixel| *pixel < count)).then_some(Self { colors, pixels })
    }

    fn png(&self) -> Option<Vec<u8>> {
        let image = RgbaImage::from_fn(SIDE, SIDE, |x, y| Rgba(self.colors[usize::from(self.pixels[(y * SIDE + x) as usize])]));
        let mut png = Vec::new();
        image.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).ok()?;
        Some(png)
    }
}

type Color = [f32; 4];

/// Scales an icon into the square. The colors are multiplied by their opacity, or
/// see-through pixels would darken the edges. `resize` expects numbers up to 1.
fn fit(icon: &RgbaImage) -> Option<Vec<Color>> {
    let (width, height) = icon.dimensions();
    if width == 0 || height == 0 || width.max(height) > 2048 { return None; }
    let scale = SIDE as f32 / width.max(height) as f32;
    let side = |length: u32| ((length as f32 * scale).round() as u32).clamp(1, SIDE);
    let whole = image::ImageBuffer::<Rgba<f32>, Vec<f32>>::from_fn(width, height, |x, y| {
        let [r, g, b, a] = icon.get_pixel(x, y).0.map(|part| f32::from(part) / 255.0);
        Rgba([r * a, g * a, b * a, a])
    });
    let small = image::imageops::resize(&whole, side(width), side(height), image::imageops::FilterType::CatmullRom);
    let mut pixels = vec![[0.0; 4]; PIXELS];
    let (left, top) = ((SIDE - small.width()) / 2, (SIDE - small.height()) / 2);
    for (x, y, pixel) in small.enumerate_pixels() {
        let pixel = pixel.0.map(|part| part * 255.0);
        let alpha = pixel[3].clamp(0.0, 255.0);
        pixels[((y + top) * SIDE + x + left) as usize] = pixel.map(|part| part.clamp(0.0, alpha));
    }
    pixels.iter().any(|pixel| pixel[3] > 8.0).then_some(pixels)
}

fn distance(a: &Color, b: &Color) -> f32 { a.iter().zip(b).map(|(a, b)| (a - b) * (a - b)).sum() }

fn average(pixels: &[Color]) -> Color {
    let mut sum = [0.0; 4];
    for pixel in pixels { for (sum, part) in sum.iter_mut().zip(pixel) { *sum += part; } }
    sum.map(|sum| sum / pixels.len() as f32)
}

/// Finds the colors that come closest: splits the largest differences first, then moves every
/// color to the middle of the pixels that use it.
fn reduce(pixels: &[Color], most: usize) -> Icon {
    let spread = |group: &[Color]| (0..4).map(|part| {
        let mean = group.iter().map(|pixel| pixel[part]).sum::<f32>() / group.len() as f32;
        (part, group.iter().map(|pixel| (pixel[part] - mean).powi(2)).sum::<f32>())
    }).max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((0, 0.0));
    let mut groups = vec![pixels.to_vec()];
    while groups.len() < most {
        let Some((index, part)) = groups.iter().enumerate().map(|(index, group)| (index, spread(group))).filter(|(_, (_, error))| *error > 1.0)
            .max_by(|a, b| a.1.1.total_cmp(&b.1.1)).map(|(index, (part, _))| (index, part)) else { break };
        let group = groups.swap_remove(index);
        let mean = group.iter().map(|pixel| pixel[part]).sum::<f32>() / group.len() as f32;
        let (low, high): (Vec<Color>, Vec<Color>) = group.into_iter().partition(|pixel| pixel[part] <= mean);
        groups.extend([low, high].into_iter().filter(|group| !group.is_empty()));
    }
    let mut colors: Vec<Color> = groups.iter().map(|group| average(group)).collect();
    let nearest = |colors: &[Color], pixel: &Color| (0..colors.len()).min_by(|a, b| distance(&colors[*a], pixel).total_cmp(&distance(&colors[*b], pixel))).unwrap_or(0);
    for _ in 0..6 {
        let mut users = vec![Vec::new(); colors.len()];
        for pixel in pixels { users[nearest(&colors, pixel)].push(*pixel); }
        colors = users.iter().filter(|users| !users.is_empty()).map(|users| average(users)).collect();
    }
    let plain = |color: &Color| {
        let alpha = color[3].round();
        if alpha < 1.0 { return [0; 4]; }
        let part = |part: f32| (part * 255.0 / color[3]).round().clamp(0.0, 255.0) as u8;
        [part(color[0]), part(color[1]), part(color[2]), alpha as u8]
    };
    // See-through ones first, and then by brightness, so that neighbors get similar numbers.
    colors.sort_by(|a, b| {
        let key = |color: &Color| { let [r, g, b, a] = plain(color).map(u32::from); (a == 255, if a == 255 { r * 3 + g * 6 + b } else { a }) };
        key(a).cmp(&key(b))
    });
    Icon { pixels: pixels.iter().map(|pixel| nearest(&colors, pixel) as u8).collect(), colors: colors.iter().map(plain).collect() }
}

/// Another device that said it does not have an app: since which day, and how many times.
#[derive(Debug, Clone, Copy, Serialize, Deserialize)]
struct Refusal { day: i64, times: u32 }

impl Refusal {
    /// A day at first, because that device may still hear of the app, and later about a month.
    fn holds(&self, today: i64) -> bool { (0..1 << self.times.saturating_sub(1).min(5)).contains(&today.saturating_sub(self.day)) }
}

/// The first line of a file. The answer that brought the name and the icon follows.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Note {
    id: String,
    /// The day on which another device last confirmed this.
    #[serde(default)] confirmed: i64,
    #[serde(default)] refused: BTreeMap<String, Refusal>,
}

fn print_of(answer: &[u8]) -> u32 { u32::from_be_bytes(Sha256::digest(answer)[..4].try_into().expect("four bytes")) }

struct Want { print: Option<u32>, refused: BTreeMap<String, Refusal>, asked: Option<i64> }

#[derive(Default)]
struct State {
    wanted: HashMap<String, Want>,
    /// When to try again what no device could look up, and how often that has happened.
    later: HashMap<String, (Instant, u32)>,
    /// IDs of new dictations that were looked at since the start.
    seen: HashSet<String>,
    /// IDs that are not installed here. Looking that up can mean listing every app.
    absent: HashSet<String>,
}

pub struct Badges {
    dir: PathBuf,
    apps: Box<dyn Apps>,
    state: Mutex<State>,
    /// Files are read and replaced as a whole, so only one change at a time.
    files: Mutex<()>,
    today: Box<dyn Fn() -> i64 + Send + Sync>,
    /// Tells running links that there is something to ask.
    poke: Box<dyn Fn() + Send + Sync>,
    /// A name or an icon arrived.
    arrived: Box<dyn Fn() + Send + Sync>,
}

impl Badges {
    pub fn new(dir: PathBuf, apps: impl Apps + 'static, poke: impl Fn() + Send + Sync + 'static, arrived: impl Fn() + Send + Sync + 'static) -> Self {
        let today = || std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |since| since.as_secs() as i64 / 86_400);
        Self { dir, apps: Box::new(apps), state: Mutex::default(), files: Mutex::default(), today: Box::new(today), poke: Box::new(poke), arrived: Box::new(arrived) }
    }

    fn state(&self) -> std::sync::MutexGuard<'_, State> { self.state.lock().unwrap_or_else(std::sync::PoisonError::into_inner) }

    fn path(&self, id: &str) -> PathBuf {
        self.dir.join(Sha256::digest(id)[..12].iter().map(|byte| format!("{byte:02x}")).collect::<String>())
    }

    fn read(path: &std::path::Path) -> Option<(Note, Vec<u8>)> {
        let mut bytes = Vec::new();
        std::fs::File::open(path).ok()?.take(64 << 10).read_to_end(&mut bytes).ok()?;
        let line = bytes.iter().position(|byte| *byte == b'\n')?;
        Some((serde_json::from_slice(&bytes[..line]).ok()?, bytes.split_off(line + 1)))
    }

    fn load(&self, id: &str) -> Option<(Note, Vec<u8>)> { Self::read(&self.path(id)).filter(|(note, _)| note.id == id) }

    fn change(&self, id: &str, change: impl FnOnce(&mut Note, &mut Vec<u8>)) {
        let _files = self.files.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let (mut note, mut answer) = self.load(id).unwrap_or_else(|| (Note { id: id.to_string(), ..Note::default() }, Vec::new()));
        change(&mut note, &mut answer);
        let saved = serde_json::to_vec(&note).map_err(std::io::Error::other).and_then(|mut bytes| {
            bytes.push(b'\n');
            bytes.extend(&answer);
            std::fs::create_dir_all(&self.dir)?;
            let new = self.dir.join("new");
            std::fs::write(&new, bytes)?;
            std::fs::rename(new, self.path(id))
        });
        if let Err(error) = saved { log::warn!("sync: could not save the name of an app: {error}"); }
        self.make_room();
    }

    /// Removes the apps that were not touched for the longest time.
    fn make_room(&self) {
        let Ok(files) = std::fs::read_dir(&self.dir) else { return };
        let mut files: Vec<_> = files.flatten().filter_map(|file| Some((file.metadata().ok()?.modified().ok()?, file.path()))).collect();
        if files.len() <= MAX_APPS { return; }
        files.sort();
        for (_, path) in &files[..files.len() - MAX_APPS] { let _ = std::fs::remove_file(path); }
    }

    /// The names of all apps that another device told about, by ID.
    pub fn names(&self) -> BTreeMap<String, String> {
        let Ok(files) = std::fs::read_dir(&self.dir) else { return BTreeMap::new() };
        files.flatten().filter_map(|file| {
            let (note, answer) = Self::read(&file.path())?;
            Some((note.id, Badge::read(&answer)?.name))
        }).collect()
    }

    /// Somebody looks at this app. Returns its icon as PNG if another device sent one, and
    /// asks for it otherwise. Reads files.
    pub fn show(&self, id: &str) -> Option<Vec<u8>> {
        let id = clean_id(id)?;
        let known = self.load(&id);
        let (badge, print) = match &known {
            Some((_, answer)) if !answer.is_empty() => (Badge::read(answer), Some(print_of(answer))),
            _ => (None, None),
        };
        let today = (self.today)();
        let note = known.map(|(note, _)| note).unwrap_or_default();
        let current = badge.is_some() && (0..CURRENT_DAYS).contains(&today.saturating_sub(note.confirmed));
        if !current && !self.has(&id) { self.want(id, print, note.refused); }
        badge?.icon?.png()
    }

    /// Whether the app is installed here. Asked for whatever has no icon here, so an app that
    /// gets installed later is found before this is.
    fn has(&self, id: &str) -> bool {
        if self.state().absent.contains(id) { return false; }
        if self.apps.is_installed(id) { return true; }
        let mut state = self.state();
        if state.absent.len() >= 512 { state.absent.clear(); }
        state.absent.insert(id.to_string());
        false
    }

    fn want(&self, id: String, print: Option<u32>, refused: BTreeMap<String, Refusal>) {
        {
            let mut state = self.state();
            if state.wanted.contains_key(&id) || state.later.get(&id).is_some_and(|(at, _)| *at > Instant::now()) { return; }
            if state.wanted.len() >= MAX_WANTED {
                let Some(old) = state.wanted.iter().find(|(_, want)| want.asked.is_none()).map(|(id, _)| id.clone()) else { return };
                state.wanted.remove(&old);
            }
            state.wanted.insert(id, Want { print, refused, asked: None });
        }
        (self.poke)();
    }

    /// A new dictation came from this app. Unlike older ones it may be on screen any moment.
    pub fn note(self: &std::sync::Arc<Self>, id: &str) {
        let Some(id) = clean_id(id) else { return };
        {
            let mut state = self.state();
            if state.seen.len() >= 512 { state.seen.clear(); }
            if !state.seen.insert(id.clone()) { return; }
        }
        let badges = self.clone();
        tokio::task::spawn_blocking(move || { badges.show(&id); });
    }

    /// What to ask this device for now. `session` is whoever carries the question.
    pub fn questions(&self, peer: &str, session: i64, most: usize) -> Vec<(String, String)> {
        let today = (self.today)();
        let mut state = self.state();
        state.wanted.iter_mut()
            .filter(|(_, want)| want.asked.is_none() && !want.refused.get(peer).is_some_and(|refusal| refusal.holds(today)))
            .take(most)
            .map(|(id, want)| {
                want.asked = Some(session);
                (id.clone(), want.print.map_or_else(|| id.clone(), |print| format!("{print:08x} {id}")))
            }).collect()
    }

    /// The session has ended, and others may ask what it left open.
    pub fn hang_up(&self, session: i64) {
        for want in self.state().wanted.values_mut().filter(|want| want.asked == Some(session)) { want.asked = None; }
    }

    /// Another device answered a question about `id`.
    pub fn learn(&self, peer: &str, id: &str, answer: Vec<u8>) {
        let today = (self.today)();
        let kind = answer.first().copied().unwrap_or(UNKNOWN);
        match kind {
            NOT_NOW => {
                let mut state = self.state();
                state.wanted.remove(id);
                if state.later.len() >= MAX_WANTED { state.later.clear(); }
                let (at, times) = state.later.entry(id.to_string()).or_insert((Instant::now(), 0));
                *at = Instant::now() + LATER * 4u32.pow(*times);
                *times = (*times + 1).min(5);
            }
            BADGE if Badge::read(&answer).is_some() => {
                self.change(id, |note, kept| { note.confirmed = today; note.refused.clear(); *kept = answer; });
                self.state().wanted.remove(id);
                (self.arrived)();
            }
            SAME => {
                self.change(id, |note, _| note.confirmed = today);
                self.state().wanted.remove(id);
            }
            // It has nothing, or nothing that can be read.
            _ => {
                let mut refusal = Refusal { day: today, times: 1 };
                self.change(id, |note, _| {
                    refusal.times += note.refused.get(peer).map_or(0, |refusal| refusal.times);
                    note.refused.insert(peer.to_string(), refusal);
                });
                if let Some(want) = self.state().wanted.get_mut(id) { want.asked = None; want.refused.insert(peer.to_string(), refusal); }
                // Another device may have it.
                (self.poke)();
            }
        }
    }

    /// Looks up what another device asks for, away from the link.
    pub fn answer(self: &std::sync::Arc<Self>, question: String) -> oneshot::Receiver<Vec<u8>> {
        let (tell, told) = oneshot::channel();
        let badges = self.clone();
        tokio::task::spawn_blocking(move || { let _ = tell.send(badges.look_up(&question)); });
        told
    }

    fn look_up(&self, question: &str) -> Vec<u8> {
        let known = question.split_once(' ').filter(|(print, _)| print.len() == 8).and_then(|(print, id)| Some((u32::from_str_radix(print, 16).ok()?, id)));
        let (print, id) = known.map_or((None, question), |(print, id)| (Some(print), id));
        let Some(id) = clean_id(id) else { return vec![UNKNOWN] };
        let own = match self.apps.find(&id) {
            Found::App { name, icon } => Badge::write(&name, icon.as_ref()).or_else(|| Some(Badge { name: clean_name(&name)?, icon: None }.bytes())),
            Found::Missing => None,
            Found::Unsure => return vec![NOT_NOW],
        };
        if let Some(own) = own { return if print == Some(print_of(&own)) { vec![SAME] } else { own }; }
        // This device only heard of it as well. That is good enough for a first answer, but a
        // copy cannot confirm another copy.
        let copy = self.load(&id).map(|(_, answer)| answer).filter(|answer| !answer.is_empty());
        match copy {
            Some(copy) if print != Some(print_of(&copy)) => copy,
            None if self.state().wanted.get(&id).is_some_and(|want| want.asked.is_some()) => vec![NOT_NOW],
            _ => vec![UNKNOWN],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Nothing;
    impl Apps for Nothing {
        fn is_installed(&self, _: &str) -> bool { false }
        fn find(&self, _: &str) -> Found { Found::Missing }
    }

    fn badges(day: &std::sync::Arc<std::sync::atomic::AtomicI64>) -> Badges {
        let day = day.clone();
        let mut badges = Badges::new(std::env::temp_dir().join(format!("verenu-badges-{}", uuid::Uuid::new_v4())), Nothing, || {}, || {});
        badges.today = Box::new(move || day.load(std::sync::atomic::Ordering::Relaxed));
        badges
    }

    /// A busy picture, harder than most icons.
    fn picture(side: u32) -> RgbaImage {
        RgbaImage::from_fn(side, side, |x, y| {
            let (x, y) = (x as f32 / side as f32, y as f32 / side as f32);
            let inside = (x - 0.5).hypot(y - 0.5) < 0.48;
            let wave = |by: f32| ((x * by).sin() * (y * by * 1.3).cos() * 127.0 + 128.0) as u8;
            Rgba([wave(9.0), wave(14.0), wave(23.0), if inside { 255 } else { 0 }])
        })
    }

    #[test]
    fn any_icon_fits_into_one_packet_and_still_looks_like_itself() {
        let mut state = 7u32;
        let noise = RgbaImage::from_fn(512, 512, |_, _| { state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); Rgba([(state >> 24) as u8, (state >> 16) as u8, (state >> 8) as u8, 255]) });
        let long = "w".repeat(500);
        for (name, icon) in [("Picture", picture(256)), ("Tiny", picture(16)), ("Noise", noise), (long.as_str(), picture(64)), ("Wide", RgbaImage::from_pixel(300, 20, Rgba([9, 80, 200, 255])))] {
            let answer = Badge::write(name, Some(&icon)).unwrap();
            assert!(answer.len() <= MAX_ANSWER, "{name}: {}", answer.len());
            let badge = Badge::read(&answer).unwrap();
            assert!(name.starts_with(&badge.name));
            let png = image::load_from_memory_with_format(&badge.icon.unwrap().png().unwrap(), image::ImageFormat::Png).unwrap().into_rgba8();
            assert_eq!(png.dimensions(), (SIDE, SIDE));
        }
        let back = Badge::read(&Badge::write("Picture", Some(&picture(48))).unwrap()).unwrap().icon.unwrap();
        let error = picture(48).pixels().zip(&back.pixels).filter(|(pixel, _)| pixel[3] == 255)
            .map(|(pixel, index)| (0..3).map(|part| (f32::from(pixel[part]) - f32::from(back.colors[usize::from(*index)][part])).powi(2)).sum::<f32>() / 3.0).sum::<f32>() / PIXELS as f32;
        assert!(error.sqrt() < 30.0, "off by {}", error.sqrt());
    }

    #[test]
    fn an_icon_without_a_visible_pixel_is_no_icon() {
        assert!(Badge::write("Empty", Some(&RgbaImage::new(32, 32))).is_none());
        assert!(fit(&RgbaImage::new(0, 0)).is_none());
        assert!(fit(&RgbaImage::from_pixel(4096, 1, Rgba([1, 2, 3, 255]))).is_none());
    }

    #[test]
    fn damaged_and_oversized_answers_are_refused() {
        let good = Badge::write("Editor", Some(&picture(48))).unwrap();
        // Whatever arrives, nothing may panic, and every icon that is accepted is complete.
        for index in 0..good.len() {
            for flip in [1, 0x80, 0xff] {
                let mut bad = good.clone();
                bad[index] ^= flip;
                if let Some(icon) = Badge::read(&bad).and_then(|badge| badge.icon) { assert!(icon.png().is_some()); }
            }
            if let Some(badge) = Badge::read(&good[..index]) { assert!(badge.icon.is_none(), "cut at {index}"); }
        }
        let mut long = good.clone();
        long.resize(MAX_ANSWER + 1, 0);
        assert!(Badge::read(&long).is_none());

        // A small answer that unpacks to a huge one, and one that is short of pixels.
        for pixels in [50 << 20, PIXELS + 1, PIXELS - 1] {
            let mut bomb = vec![BADGE, 4]; bomb.extend(b"Bomb"); bomb.extend([1, 0, 9, 9, 9]);
            let mut packer = flate2::write::DeflateEncoder::new(bomb, flate2::Compression::best());
            packer.write_all(&vec![0; pixels]).unwrap();
            let mut bomb = packer.finish().unwrap();
            bomb.truncate(MAX_ANSWER);
            assert!(Badge::read(&bomb).unwrap().icon.is_none(), "{pixels}");
        }
        for text in ["<svg xmlns='http://www.w3.org/2000/svg'><script>alert(1)</script></svg>", "<!doctype html>", "\u{89}PNG\r\n"] {
            assert!(Badge::read(text.as_bytes()).is_none());
            let mut inside = vec![BADGE, 1, b'X']; inside.extend(text.as_bytes());
            assert!(Badge::read(&inside).unwrap().icon.is_none());
        }
    }

    #[test]
    fn names_are_plain_and_short() {
        assert_eq!(clean_name("  Tik\u{202e}Tok\n\0 ").unwrap(), "TikTok");
        assert_eq!(clean_name("<b>Bold</b>").unwrap(), "<b>Bold</b>", "text stays text, and the page shows it as text");
        assert_eq!(clean_name("\u{200b}\u{7}"), None);
        assert!(clean_name(&"é".repeat(300)).unwrap().len() <= MAX_NAME);
        assert_eq!(clean_id("?::tab"), None);
        assert_eq!(clean_id("Unknown"), None);
        assert_eq!(clean_id(&"a".repeat(161)), None);
    }

    #[test]
    fn asks_once_and_remembers_the_answer() {
        let day = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(20_000));
        let badges = badges(&day);
        let advance = |days| { day.fetch_add(days, std::sync::atomic::Ordering::Relaxed); };
        assert!(badges.show("Com.Example.Editor").is_none());
        assert_eq!(badges.questions("phone", 1, 9), [("com.example.editor".to_string(), "com.example.editor".to_string())]);
        assert!(badges.questions("phone", 1, 9).is_empty() && badges.questions("tablet", 2, 9).is_empty(), "one device at a time");
        badges.hang_up(1);
        assert_eq!(badges.questions("tablet", 2, 9).len(), 1, "a lost link does not lose the question");
        let answer = Badge::write("Editor", Some(&picture(48))).unwrap();
        badges.learn("tablet", "com.example.editor", answer.clone());
        assert!(badges.show("com.example.editor").unwrap().starts_with(b"\x89PNG"));
        assert_eq!(badges.names()["com.example.editor"], "Editor");
        assert!(badges.questions("phone", 1, 9).is_empty());

        // A month later it is only checked, with a few bytes.
        advance(31);
        assert!(badges.show("com.example.editor").is_some());
        let (_, question) = badges.questions("phone", 1, 9).remove(0);
        assert_eq!(question, format!("{:08x} com.example.editor", print_of(&answer)));
        badges.learn("phone", "com.example.editor", vec![SAME]);
        assert!(badges.show("com.example.editor").is_some());
        assert!(badges.questions("phone", 1, 9).is_empty());
        std::fs::remove_dir_all(&badges.dir).unwrap();
    }

    #[test]
    fn a_device_without_the_app_is_not_asked_again_soon() {
        let day = std::sync::Arc::new(std::sync::atomic::AtomicI64::new(20_000));
        let badges = badges(&day);
        let mut asked = Vec::new();
        for today in 0..100 {
            badges.show("gone.exe");
            if !badges.questions("phone", 1, 9).is_empty() { asked.push(today); badges.learn("phone", "gone.exe", vec![UNKNOWN]); }
            assert!(badges.questions("phone", 1, 9).is_empty());
            // As after a restart.
            *badges.state() = State::default();
            day.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
        assert_eq!(asked, [0, 1, 3, 7, 15, 31, 63, 95]);
        badges.show("gone.exe");
        assert_eq!(badges.questions("tablet", 2, 9).len(), 1, "another device may have it");
        badges.learn("tablet", "gone.exe", vec![9, 9, 9]);
        assert!(badges.questions("tablet", 2, 9).is_empty(), "nonsense counts as a no");
        std::fs::remove_dir_all(&badges.dir).unwrap();
    }

    #[test]
    fn a_device_that_cannot_look_now_is_not_asked_in_a_loop() {
        let badges = badges(&std::sync::Arc::default());
        badges.show("app");
        assert_eq!(badges.questions("phone", 1, 9).len(), 1);
        badges.learn("phone", "app", vec![NOT_NOW]);
        badges.show("app");
        assert!(badges.questions("phone", 1, 9).is_empty());
        badges.state().later.get_mut("app").unwrap().0 = Instant::now();
        badges.show("app");
        assert_eq!(badges.questions("phone", 1, 9).len(), 1, "it is not a refusal, so it does not count for a day");
    }

    #[test]
    fn the_cache_stays_small() {
        let badges = badges(&std::sync::Arc::default());
        let answer = Badge::write("App", Some(&picture(48))).unwrap();
        for index in 0..MAX_APPS + 20 { badges.learn("phone", &format!("app{index}"), answer.clone()); }
        let files = std::fs::read_dir(&badges.dir).unwrap().flatten().map(|file| file.metadata().unwrap().len()).collect::<Vec<_>>();
        assert_eq!(files.len(), MAX_APPS);
        assert!(files.iter().sum::<u64>() < 450_000);
        std::fs::remove_dir_all(&badges.dir).unwrap();
    }

    #[test]
    fn a_changed_file_never_becomes_an_icon() {
        let badges = badges(&std::sync::Arc::default());
        badges.learn("phone", "app", Badge::write("App", Some(&picture(48))).unwrap());
        std::fs::write(badges.path("app"), b"{\"id\":\"other\"}\nx").unwrap();
        assert!(badges.show("app").is_none());
        std::fs::write(badges.path("app"), [0xff; 90]).unwrap();
        assert!(badges.show("app").is_none() && badges.names().is_empty());
        std::fs::remove_dir_all(&badges.dir).unwrap();
    }

    /// Sizes and looks for a folder of real icons:
    /// `VERENU_ICONS=in VERENU_BADGES=out cargo test real_icons -- --ignored --nocapture`
    #[test]
    #[ignore = "needs a folder of PNG icons"]
    fn real_icons() {
        let out = PathBuf::from(std::env::var_os("VERENU_BADGES").expect("an output folder"));
        let badges = Badges::new(out.join("app-badges"), Nothing, || {}, || {});
        let mut sizes = Vec::new();
        for file in std::fs::read_dir(std::env::var_os("VERENU_ICONS").expect("a folder of icons")).unwrap().flatten() {
            let id = file.path().file_stem().unwrap().to_string_lossy().to_lowercase();
            let answer = Badge::write(&id, Some(&image::open(file.path()).unwrap().into_rgba8())).unwrap();
            let icon = Badge::read(&answer).unwrap().icon.unwrap();
            std::fs::write(out.join(format!("{id}.png")), icon.png().unwrap()).unwrap();
            sizes.push((answer.len(), icon.colors.len()));
            badges.learn("phone", &id, answer);
        }
        sizes.sort_unstable();
        let at = |part: usize| sizes[(sizes.len() - 1) * part / 100].0;
        println!("{} icons: smallest {}, median {}, p90 {}, largest {}; colors {:?}", sizes.len(), at(0), at(50), at(90), at(100), sizes.iter().map(|size| size.1).collect::<Vec<_>>());
    }
}
