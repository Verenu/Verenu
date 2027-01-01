use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::github_access::{self, Site};
use serde::Serialize;

const UNREADABLE_UPDATE_DATA: &str =
    "GitHub returned update data Verenu could not read. Try again later.";

#[derive(Clone, Debug)]
struct GhRelease {
    tag_name: String,
    name: Option<String>,
    prerelease: bool,
    assets: Vec<GhAsset>,
}

/// What a release changed, short enough for a small card.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseHighlights {
    items: Vec<String>,
    url: String,
}

#[derive(Clone, Debug)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    /// From the release's own `SHA256SUMS.txt`.
    sha256: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallMode {
    #[allow(dead_code)]
    Install,
    Download,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub download_url: String,
    pub asset_name: String,
    pub install_mode: InstallMode,
    pub install_hint: Option<String>,
}

#[allow(dead_code)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum UpdateTarget {
    Windows,
    WindowsMsi,
    MacOsAppleSilicon,
    MacOsIntel,
    LinuxArch,
    LinuxAppImage,
    LinuxDownload,
    AndroidArm64,
    AndroidX86_64,
    Unsupported,
}

#[derive(Debug, PartialEq, Eq)]
enum VersionPart {
    Numeric(u64),
    Text(String),
}

#[derive(Debug, PartialEq, Eq)]
struct ParsedVersion {
    core: (u64, u64, u64),
    prerelease: Option<Vec<VersionPart>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateChannel {
    Stable,
    Beta,
}

const RELEASE_REPO: &str = "Verenu/Verenu";

/// What people read when a request failed. A limit has its own text.
fn in_words(error: anyhow::Error) -> anyhow::Error {
    match error.downcast_ref::<reqwest::Error>() {
        Some(request) => anyhow::anyhow!(request_error_message(request)),
        None => error,
    }
}

pub(crate) fn request_error_message(error: &reqwest::Error) -> String {
    if let Some(status) = error.status() {
        return update_status_error_message(status.as_u16()).to_owned();
    }
    if error.is_timeout() {
        return "The GitHub update service took too long to respond. Check your internet connection and try again.".into();
    }
    if error.is_connect() {
        return "Could not reach GitHub's update service. Check your internet connection and try again.".into();
    }
    if error.is_decode() {
        return UNREADABLE_UPDATE_DATA.into();
    }
    "Could not retrieve or download the update from GitHub. Try again later.".into()
}

fn update_status_error_message(status: u16) -> &'static str {
    match status {
        401 | 403 => "GitHub could not provide the requested update resource. Try again later.",
        408 | 504 => "The GitHub update service took too long to respond. Check your internet connection and try again.",
        429 => "GitHub is limiting update requests. Wait a moment and try again.",
        500..=599 => "GitHub's update service is temporarily unavailable. Try again later.",
        404 => "The requested release or installer asset was not found. Check for updates again.",
        _ => "GitHub could not provide the requested update data. Try again later.",
    }
}

pub fn is_authorized_release_asset_url(url: &str) -> bool {
    let Ok(parsed) = reqwest::Url::parse(url) else {
        return false;
    };
    if parsed.scheme() != "https"
        || parsed.host_str() != Some("github.com")
        || !parsed.username().is_empty()
        || parsed.password().is_some()
        || parsed.port().is_some()
        || parsed.query().is_some()
        || parsed.fragment().is_some()
    {
        return false;
    }

    let Some(segments) = parsed.path_segments() else {
        return false;
    };
    let segments: Vec<&str> = segments.collect();
    let [owner, repo, releases, download, tag, asset] = segments.as_slice() else {
        return false;
    };

    let is_expected_repo = |expected_repo_path: &str| {
        let mut expected = expected_repo_path.split('/');
        let expected_owner = expected.next().unwrap_or_default();
        let expected_repo = expected.next().unwrap_or_default();
        owner.eq_ignore_ascii_case(expected_owner) && repo.eq_ignore_ascii_case(expected_repo)
    };
    if !is_expected_repo(RELEASE_REPO)
        || !releases.eq_ignore_ascii_case("releases")
        || !download.eq_ignore_ascii_case("download")
    {
        return false;
    }

    let is_suspicious = |s: &str| {
        let lower = s.to_ascii_lowercase();
        s.is_empty()
            || s == "."
            || s == ".."
            || s.contains('/')
            || s.contains('\\')
            || lower.contains("%2e")
            || lower.contains("%2f")
            || lower.contains("%5c")
    };
    !is_suspicious(tag) && !is_suspicious(asset)
}

/// The newest release of a channel, whatever it can be installed on, and what this device can
/// get from it.
#[derive(Debug)]
pub struct Look {
    pub newest: Option<String>,
    pub update: Option<UpdateInfo>,
}

/// Looks for something newer than this version.
pub async fn check(channel: UpdateChannel) -> anyhow::Result<Look> { look(channel, true).await }

pub async fn latest_installable(channel: UpdateChannel) -> anyhow::Result<Option<UpdateInfo>> {
    Ok(look(channel, false).await?.update)
}

/// Whether the stable channel has a build for this device. Desktop always does.
/// Android starts with nightly builds only, so it asks GitHub.
pub async fn stable_available() -> anyhow::Result<bool> {
    let target = tokio::task::spawn_blocking(current_update_target).await?;
    if !is_android(target) {
        return Ok(true);
    }
    let _consent = crate::legal_consent::network_permit().await?;
    let stable = async { Source::open()?.stable(target, &|_| true, false).await };
    Ok(in_time(stable).await?.offer.is_some())
}

fn is_android(target: UpdateTarget) -> bool {
    matches!(target, UpdateTarget::AndroidArm64 | UpdateTarget::AndroidX86_64)
}

async fn in_time<T>(work: impl std::future::Future<Output = anyhow::Result<T>>) -> anyhow::Result<T> {
    match tokio::time::timeout(Duration::from_secs(120), work).await {
        Ok(result) => result.map_err(in_words),
        Err(_) => Err(anyhow::anyhow!(update_status_error_message(408))),
    }
}

async fn look(channel: UpdateChannel, require_newer: bool) -> anyhow::Result<Look> {
    let target = tokio::task::spawn_blocking(current_update_target).await?;
    let current = current_package_version();
    let found = {
        let _consent = crate::legal_consent::network_permit().await?;
        let wanted = |version: &str| !require_newer || may_be_newer(version, &current);
        in_time(async { Source::open()?.find(channel, target, &wanted, false).await }).await?
    };
    let Some((asset, install_mode)) = found.offer else { return Ok(Look { newest: found.newest, update: None }) };
    let display_version = installer_version(&asset.name).expect("selected installer version");
    #[cfg(target_os = "macos")]
    let install_mode = if tokio::task::spawn_blocking(crate::system::mac_updater::can_replace_app).await? {
        InstallMode::Install
    } else {
        install_mode
    };
    if !should_offer_release(&display_version, &current, require_newer) {
        return Ok(Look { newest: found.newest, update: None });
    }
    let install_hint = match target {
        UpdateTarget::LinuxArch => Some("Verenu will check the download, ask for your password to install the package, then restart by itself.".into()),
        UpdateTarget::LinuxAppImage => Some("Verenu will check the download, replace this AppImage, and restart by itself. The previous one stays beside it.".into()),
        UpdateTarget::LinuxDownload => Some("Verenu cannot update this kind of install by itself. Download the AppImage, or update with your package manager.".into()),
        UpdateTarget::Windows if install_mode == InstallMode::Install => Some("Verenu will check the download, install it, and restart by itself.".into()),
        UpdateTarget::WindowsMsi => Some("This Verenu was installed from the MSI package. Download the new one and open it to update.".into()),
        UpdateTarget::MacOsAppleSilicon | UpdateTarget::MacOsIntel if install_mode == InstallMode::Install => Some("Verenu will check the download, replace the app, and restart by itself.".into()),
        UpdateTarget::AndroidArm64 | UpdateTarget::AndroidX86_64 => Some("Verenu will download and verify the APK. Android will ask you to approve installation. If prompted, allow updates from Verenu, then tap Update Verenu again.".into()),
        _ => None,
    };
    Ok(Look { newest: found.newest, update: Some(UpdateInfo {
        version: display_version,
        download_url: asset.browser_download_url,
        asset_name: asset.name,
        install_mode,
        install_hint,
    }) })
}

/// One release in GitHub's feed. A tag that was never released is listed as well, and looks the
/// same except that it has no files.
#[derive(Debug)]
struct Entry { tag: String, title: String, notes: String }

#[derive(Debug, Default)]
struct Found { newest: Option<String>, offer: Option<(GhAsset, InstallMode)> }

impl Found {
    fn saw(&mut self, version: String) {
        if self.newest.as_ref().is_none_or(|newest| compare_versions(&version, newest).is_gt()) { self.newest = Some(version); }
    }

    fn offered(&self) -> Option<String> { installer_version(&self.offer.as_ref()?.0.name) }

    fn add(&mut self, release: &GhRelease, channel: UpdateChannel, target: UpdateTarget) {
        release.assets.iter().filter_map(|asset| installer_version(&asset.name)).for_each(|version| self.saw(version));
        let Some((_, asset, mode)) = select_compatible_release(std::slice::from_ref(release), channel, target) else { return };
        let version = installer_version(&asset.name).unwrap_or_default();
        if self.offered().is_none_or(|offered| compare_versions(&version, &offered).is_gt()) { self.offer = Some((asset.clone(), mode)); }
    }
}

/// Where releases are read from. Neither the feed nor the release files count towards the hourly
/// limit of GitHub's API (see `github_access`).
struct Source { base: String, folder: Option<PathBuf> }

/// The feed has ten entries a page. A device that is further behind gets a newer version anyway.
const FEED_PAGES: usize = 3;
const MOST_CHECKSUMS: usize = 128 * 1024;

/// The files of a release, by the address of its checksums. Files can be added to a release later,
/// so this only saves asking twice in a row. Installing always reads them again.
type Known = BTreeMap<String, (Instant, Vec<GhAsset>)>;
static RELEASES: Mutex<Known> = Mutex::new(BTreeMap::new());
const KNOWN_FOR: Duration = Duration::from_secs(3600);

impl Source {
    fn open() -> anyhow::Result<Self> {
        Ok(Self { base: format!("{}/{RELEASE_REPO}", Site::Web.address()?), folder: Some(crate::app_data_dir().join("lists")) })
    }

    /// The best release for this device among those that are `wanted` by version. `fresh` reads
    /// the checksums again.
    async fn find(&self, channel: UpdateChannel, target: UpdateTarget, wanted: &(dyn Fn(&str) -> bool + Sync), fresh: bool) -> anyhow::Result<Found> {
        if channel == UpdateChannel::Beta { return self.beta(target, wanted, fresh).await; }
        if !is_android(target) { return self.stable(target, wanted, fresh).await; }
        // Keeps Android on beta until the first stable APK is published. From then on,
        // installed builds follow the user's choice without needing an update first.
        let stable = self.stable(target, &|_| true, fresh).await?;
        if stable.offer.is_some() { Ok(stable) } else { self.beta(target, wanted, fresh).await }
    }

    /// GitHub's "latest" is never a draft or a prerelease.
    async fn stable(&self, target: UpdateTarget, wanted: &(dyn Fn(&str) -> bool + Sync), fresh: bool) -> anyhow::Result<Found> {
        let Some(tag) = self.latest_tag().await? else { return Ok(Found::default()) };
        let mut found = Found::default();
        let Some(version) = release_version(&tag) else { return Ok(found) };
        if !wanted(&version) { found.saw(version); return Ok(found); }
        if let Some(release) = self.release(&tag, None, fresh).await? { found.add(&release, UpdateChannel::Stable, target); }
        Ok(found)
    }

    async fn beta(&self, target: UpdateTarget, wanted: &(dyn Fn(&str) -> bool + Sync), fresh: bool) -> anyhow::Result<Found> {
        let mut found = Found::default();
        let mut after = None;
        for _ in 0..FEED_PAGES {
            let entries = self.feed(after.as_deref()).await?;
            let mut versions: Vec<_> = entries.iter().filter(|entry| is_beta_release_tag(&entry.tag) || release_name_indicates_beta(&entry.title))
                .filter_map(|entry| Some((release_version(&entry.tag)?, entry))).collect();
            versions.sort_by(|(left, _), (right, _)| compare_versions(right, left));
            let mut up_to_date = false;
            for (version, entry) in versions {
                if !wanted(&version) { found.saw(version); up_to_date = true; continue; }
                // The files may be of an earlier version than the tag says, never of a later one.
                if found.offered().is_some_and(|offered| compare_versions(&offered, &version).is_ge()) { break; }
                if let Some(release) = self.release(&entry.tag, Some(&entry.title), fresh).await? { found.add(&release, UpdateChannel::Beta, target); }
            }
            match entries.last() {
                Some(last) if entries.len() >= 10 && !up_to_date && found.offer.is_none() => after = Some(last.tag.clone()),
                _ => break,
            }
        }
        Ok(found)
    }

    async fn latest_tag(&self) -> anyhow::Result<Option<String>> {
        // The answer is a redirect, and its address says enough.
        let response = super::client::hardened().get(format!("{}/releases/latest", self.base)).header("User-Agent", "Verenu").send().await?;
        if let Some(limited) = github_access::refused(&response) { return Err(limited.into()); }
        if response.status() == reqwest::StatusCode::NOT_FOUND { return Ok(None); }
        let response = response.error_for_status()?;
        let to = response.headers().get(reqwest::header::LOCATION).and_then(|value| value.to_str().ok()).ok_or_else(|| anyhow::anyhow!(UNREADABLE_UPDATE_DATA))?;
        Ok(tag_in(to))
    }

    async fn feed(&self, after: Option<&str>) -> anyhow::Result<Vec<Entry>> {
        let mut url = format!("{}/releases.atom", self.base);
        if let Some(after) = after { url = format!("{url}?after={after}"); }
        let folder = self.folder.as_deref().filter(|_| after.is_none());
        let page = super::fetch::github_page(&url, folder).await?.ok_or_else(|| anyhow::anyhow!("The Verenu release repository is unavailable. Try again later."))?;
        page.text().and_then(read_feed).ok_or_else(|| anyhow::anyhow!(UNREADABLE_UPDATE_DATA))
    }

    /// A release with the files that its `SHA256SUMS.txt` lists. `None` without that file, so a
    /// release that cannot be checked is never offered.
    async fn release(&self, tag: &str, title: Option<&str>, fresh: bool) -> anyhow::Result<Option<GhRelease>> {
        let url = format!("{}/releases/download/{tag}/SHA256SUMS.txt", self.base);
        let known = RELEASES.lock().unwrap_or_else(PoisonError::into_inner).get(&url)
            .filter(|(at, _)| !fresh && at.elapsed() < KNOWN_FOR).map(|(_, assets)| assets.clone());
        let assets = match known {
            Some(assets) => assets,
            None => {
                let Some(sums) = checksums(&url).await? else { return Ok(None) };
                let assets = listed_assets(tag, &sums);
                RELEASES.lock().unwrap_or_else(PoisonError::into_inner).insert(url, (Instant::now(), assets.clone()));
                assets
            }
        };
        let prerelease = assets.iter().filter_map(|asset| installer_version(&asset.name)).any(|version| version.contains('-'));
        Ok(Some(GhRelease { tag_name: tag.into(), name: title.map(str::to_owned), prerelease, assets }))
    }

    /// The first changes of the release that `current` came with.
    async fn highlights(&self, current: &str) -> anyhow::Result<Option<ReleaseHighlights>> {
        let mut after = None;
        for _ in 0..FEED_PAGES {
            let entries = self.feed(after.as_deref()).await?;
            for entry in &entries {
                let Some(version) = release_version(&entry.tag) else { continue };
                // A tag may leave out the end of the version, such as `v0.21.0` for 0.21.0-beta.1.
                let is_current = same_version(&version, current) || !version.contains('-') && normalize_version(&version) == normalize_version(current)
                    && self.release(&entry.tag, Some(&entry.title), false).await?.is_some_and(|release| release.assets.iter().filter_map(|asset| installer_version(&asset.name)).any(|version| same_version(&version, current)));
                if is_current {
                    return Ok(Some(ReleaseHighlights { items: highlights(&notes_as_text(&entry.notes)), url: format!("https://github.com/{RELEASE_REPO}/releases/tag/{}", entry.tag) }));
                }
            }
            match entries.last() { Some(last) if entries.len() >= 10 => after = Some(last.tag.clone()), _ => break }
        }
        Ok(None)
    }
}

/// The tag at the end of a release's address. Only plain ones, because it becomes part of others.
fn tag_in(url: &str) -> Option<String> {
    let tag = url.split_once("/releases/tag/")?.1;
    let plain = |byte: u8| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_' | b'+');
    (!tag.is_empty() && tag.len() <= 100 && !tag.contains("..") && tag.bytes().all(plain)).then(|| tag.to_owned())
}

/// The feed is XML. The HTML parser reads it as well, because GitHub writes every element that
/// matters here with an end tag.
fn read_feed(xml: &str) -> Option<Vec<Entry>> {
    use scraper::{Html, Selector};
    let select = |selector| Selector::parse(selector).expect("valid feed selector");
    let document = Html::parse_document(xml);
    document.select(&select("feed")).next()?;
    let (link, title, notes) = (select("link[rel=alternate]"), select("title"), select("content"));
    Some(document.select(&select("entry")).filter_map(|entry| {
        let text = |selector| entry.select(selector).next().map(|element| element.text().collect::<String>()).unwrap_or_default();
        Some(Entry { tag: tag_in(entry.select(&link).next()?.attr("href")?)?, title: text(&title), notes: text(&notes) })
    }).collect())
}

/// Release notes as the lines that `highlights` reads.
fn notes_as_text(html: &str) -> String {
    use scraper::{Html, Node, Selector};
    let document = Html::parse_fragment(html);
    let lines = Selector::parse("h2, li").expect("valid notes selector");
    document.select(&lines).map(|element| {
        let text = element.text().collect::<String>();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ").replace('’', "'");
        if element.value().name() == "h2" { return format!("## {text}\n"); }
        // A line that starts in bold has a headline.
        let first = element.children().find(|child| !matches!(child.value(), Node::Text(text) if text.trim().is_empty()));
        let headline = first.and_then(scraper::ElementRef::wrap).filter(|first| first.value().name() == "strong").map(|first| first.text().collect::<String>());
        match headline.as_deref().map(str::trim).and_then(|headline| Some((headline, text.strip_prefix(headline)?))) {
            Some((headline, rest)) => format!("- **{headline}**{rest}\n"),
            None => format!("- {text}\n"),
        }
    }).collect()
}

async fn checksums(url: &str) -> anyhow::Result<Option<String>> {
    let mut response = super::client::get().get(url).header("User-Agent", "Verenu").send().await?;
    if let Some(limited) = github_access::refused(&response) { return Err(limited.into()); }
    if response.status() == reqwest::StatusCode::NOT_FOUND { return Ok(None); }
    response = response.error_for_status()?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        anyhow::ensure!(bytes.len() + chunk.len() <= MOST_CHECKSUMS, "Release checksum file is too large");
        bytes.extend_from_slice(&chunk);
    }
    String::from_utf8(bytes).map(Some).map_err(|_| anyhow::anyhow!(UNREADABLE_UPDATE_DATA))
}

/// The files with exactly one valid checksum, at their official address.
fn listed_assets(tag: &str, sums: &str) -> Vec<GhAsset> {
    sums.lines().filter_map(|line| {
        let name = line.split_once(char::is_whitespace)?.1.trim_start();
        let name = name.strip_prefix('*').unwrap_or(name);
        let browser_download_url = format!("https://github.com/{RELEASE_REPO}/releases/download/{tag}/{name}");
        if !is_authorized_release_asset_url(&browser_download_url) { return None; }
        Some(GhAsset { name: name.into(), browser_download_url, sha256: checksum_for_asset(sums, name)? })
    }).collect()
}

/// Whether a release may hold something newer than `current`, going by its tag. Its files decide.
pub(crate) fn may_be_newer(version: &str, current: &str) -> bool {
    is_newer(version, current) || compare_versions(version, current) == std::cmp::Ordering::Greater
}

fn select_compatible_release(
    releases: &[GhRelease],
    channel: UpdateChannel,
    target: UpdateTarget,
) -> Option<(&GhRelease, &GhAsset, InstallMode)> {
    releases
        .iter()
        .enumerate()
        .filter(|(_, release)| release_matches_channel(release, channel))
        .filter_map(|(index, release)| {
            let (asset, mode) = select_release_asset_for_target(&release.assets, target)?;
            let version = installer_version(&asset.name)?;
            is_authorized_release_asset_url(&asset.browser_download_url)
                .then_some((index, release, asset, mode, version))
        })
        .max_by(|(li, _, _, _, lv), (ri, _, _, _, rv)| {
            compare_versions(lv, rv).then_with(|| ri.cmp(li))
        })
        .map(|(_, release, asset, mode, _)| (release, asset, mode))
}

#[cfg(target_os = "linux")]
pub use resolve_verified_download as resolve_linux_download;

/// The file name and checksum of an offered update, read from GitHub again right before it is
/// installed.
pub async fn resolve_verified_download(
    url: &str,
    channel: UpdateChannel,
) -> anyhow::Result<(String, String)> {
    let target = tokio::task::spawn_blocking(current_update_target).await?;
    // The files themselves are always at their official address, also with a stand-in for GitHub.
    anyhow::ensure!(Site::Web.is_real(), "Updates cannot be installed in test sessions.");
    let _consent = crate::legal_consent::network_permit().await?;
    in_time(async { verified(&Source::open()?, url, channel, target).await }).await
}

async fn verified(source: &Source, url: &str, channel: UpdateChannel, target: UpdateTarget) -> anyhow::Result<(String, String)> {
    let (asset, _) = source.find(channel, target, &|_| true, true).await?.offer.ok_or_else(|| {
        anyhow::anyhow!("No compatible release is available. Check for updates again.")
    })?;
    anyhow::ensure!(
        asset.browser_download_url == url,
        "The update offer changed. Check for updates again before installing."
    );
    Ok((asset.name, asset.sha256))
}

fn valid_sha256(hash: &str) -> bool {
    hash.len() == 64 && hash.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn checksum_for_asset(sums: &str, name: &str) -> Option<String> {
    let matches: Vec<_> = sums
        .lines()
        .filter_map(|line| {
            let (hash, filename) = line.split_once(char::is_whitespace)?;
            let filename = filename
                .trim_start()
                .strip_prefix('*')
                .unwrap_or(filename.trim_start());
            (filename == name).then_some(hash)
        })
        .collect();
    match matches.as_slice() {
        [hash] if valid_sha256(hash) => Some(hash.to_ascii_lowercase()),
        _ => None,
    }
}

#[cfg(test)]
fn select_release(releases: &[GhRelease], channel: UpdateChannel) -> Option<&GhRelease> {
    releases
        .iter()
        .enumerate()
        .filter(|(_, release)| release_matches_channel(release, channel))
        .filter_map(|(index, release)| {
            release_installer_version(release).map(|version| (index, release, version))
        })
        .max_by(
            |(left_index, _, left_version), (right_index, _, right_version)| {
                compare_versions(left_version, right_version)
                    .then_with(|| right_index.cmp(left_index))
            },
        )
        .map(|(_, release, _)| release)
}

#[cfg(test)]
fn release_installer_version(release: &GhRelease) -> Option<String> {
    release
        .assets
        .iter()
        .find_map(|asset| installer_version(&asset.name))
}

#[cfg_attr(not(desktop), allow(dead_code))]
pub(crate) fn installer_version(asset_name: &str) -> Option<String> {
    if let Some(version) = asset_name
        .strip_prefix("verenu-")
        .and_then(|name| name.strip_suffix("-x86_64.pkg.tar.zst"))
    {
        let (version, pkgrel) = version.rsplit_once('-')?;
        if pkgrel.parse::<u32>().ok()? == 0 {
            return None;
        }
        return release_version(&version.replace('_', "-"));
    }
    let lowercase_name = asset_name.to_ascii_lowercase();
    let prefix_start = lowercase_name.find("verenu_")?;
    let version_and_platform = &asset_name[prefix_start + "verenu_".len()..];
    let version_end = version_and_platform
        .find('_')
        .unwrap_or(version_and_platform.len());
    let version = &version_and_platform[..version_end];
    let version = version
        .strip_suffix(".dmg")
        .or_else(|| version.strip_suffix(".msi"))
        .or_else(|| version.strip_suffix(".exe"))
        .unwrap_or(version);
    release_version(version)
}

fn release_matches_channel(release: &GhRelease, channel: UpdateChannel) -> bool {
    let beta_name = release_is_explicitly_beta(release);
    match channel {
        UpdateChannel::Beta => release.prerelease || is_beta_release_tag(&release.tag_name) || beta_name,
        UpdateChannel::Stable => !release.prerelease && !beta_name,
    }
}

fn release_name_indicates_beta(name: &str) -> bool {
    name.to_ascii_lowercase()
        .split(|character: char| !character.is_ascii_alphanumeric())
        .any(|word| matches!(word, "beta" | "nightly" | "preview" | "prerelease"))
}

fn release_is_explicitly_beta(release: &GhRelease) -> bool {
    release
        .name
        .as_deref()
        .map(release_name_indicates_beta)
        .unwrap_or_else(|| is_beta_release_tag(&release.tag_name))
}

pub fn is_beta_version(version: &str) -> bool {
    let version = version.to_ascii_lowercase();
    version.contains("-beta") || version.contains("-nightly") || version.contains("-dev")
}

fn is_beta_release_tag(tag: &str) -> bool {
    is_beta_version(tag)
}

pub(crate) fn release_version(tag: &str) -> Option<String> {
    let start = tag.find(|c: char| c.is_ascii_digit())?;
    let version_and_suffix = &tag[start..];
    let suffix_start = version_and_suffix
        .find(['-', '+'])
        .unwrap_or(version_and_suffix.len());
    let version_core = &version_and_suffix[..suffix_start];
    let parts: Vec<u64> = version_core
        .split('.')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;

    match parts.as_slice() {
        [major, minor, patch] => Some(format!(
            "{major}.{minor}.{patch}{}",
            &version_and_suffix[suffix_start..]
        )),
        _ => None,
    }
}

pub fn current_package_version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

fn compare_versions(left: &str, right: &str) -> std::cmp::Ordering {
    let left = release_version(left).unwrap_or_else(|| normalize_version(left));
    let right = release_version(right).unwrap_or_else(|| normalize_version(right));
    let Some(left) = parse_version(&left) else {
        return std::cmp::Ordering::Equal;
    };
    let Some(right) = parse_version(&right) else {
        return std::cmp::Ordering::Equal;
    };

    left.core
        .cmp(&right.core)
        .then_with(|| match (&left.prerelease, &right.prerelease) {
            (None, None) => std::cmp::Ordering::Equal,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (Some(_), None) => std::cmp::Ordering::Less,
            (Some(left), Some(right)) => compare_prerelease_parts(left, right),
        })
}

fn parse_version(version: &str) -> Option<ParsedVersion> {
    let suffix_start = version.find(['-', '+']).unwrap_or(version.len());
    let core = version[..suffix_start]
        .split('.')
        .map(str::parse)
        .collect::<Result<Vec<u64>, _>>()
        .ok()?;
    let core = match core.as_slice() {
        [major, minor, patch] => (*major, *minor, *patch),
        _ => return None,
    };

    let prerelease = if version.as_bytes().get(suffix_start) == Some(&b'-') {
        let prerelease_start = suffix_start + 1;
        let prerelease_end = version[prerelease_start..]
            .find('+')
            .map(|offset| prerelease_start + offset)
            .unwrap_or(version.len());
        Some(parse_prerelease_parts(
            &version[prerelease_start..prerelease_end],
        ))
    } else {
        None
    };

    Some(ParsedVersion { core, prerelease })
}

fn parse_prerelease_parts(value: &str) -> Vec<VersionPart> {
    let mut parts = Vec::new();
    let mut buffer = String::new();
    let mut buffer_is_numeric: Option<bool> = None;

    for character in value.chars() {
        if !character.is_ascii_alphanumeric() {
            push_version_part(&mut parts, &mut buffer);
            buffer_is_numeric = None;
            continue;
        }

        let is_numeric = character.is_ascii_digit();
        if buffer_is_numeric.is_some_and(|previous| previous != is_numeric) {
            push_version_part(&mut parts, &mut buffer);
        }
        buffer_is_numeric = Some(is_numeric);
        buffer.push(character);
    }
    push_version_part(&mut parts, &mut buffer);
    parts
}

fn push_version_part(parts: &mut Vec<VersionPart>, buffer: &mut String) {
    if buffer.is_empty() {
        return;
    }
    if buffer.chars().all(|character| character.is_ascii_digit()) {
        if let Ok(value) = buffer.parse() {
            parts.push(VersionPart::Numeric(value));
        } else {
            parts.push(VersionPart::Text(buffer.clone()));
        }
    } else {
        parts.push(VersionPart::Text(buffer.clone()));
    }
    buffer.clear();
}

fn compare_prerelease_parts(left: &[VersionPart], right: &[VersionPart]) -> std::cmp::Ordering {
    for (left, right) in left.iter().zip(right) {
        let ordering = match (left, right) {
            (VersionPart::Numeric(left), VersionPart::Numeric(right)) => left.cmp(right),
            (VersionPart::Numeric(_), VersionPart::Text(_)) => std::cmp::Ordering::Less,
            (VersionPart::Text(_), VersionPart::Numeric(_)) => std::cmp::Ordering::Greater,
            (VersionPart::Text(left), VersionPart::Text(right)) => left.cmp(right),
        };
        if ordering != std::cmp::Ordering::Equal {
            return ordering;
        }
    }
    left.len().cmp(&right.len())
}

fn normalize_version(tag: &str) -> String {
    let parts: Vec<u32> = tag
        .split(|c: char| !c.is_ascii_digit())
        .filter_map(|s| if s.is_empty() { None } else { s.parse().ok() })
        .take(3)
        .collect();

    match parts.as_slice() {
        [a, b, c] => format!("{a}.{b}.{c}"),
        [a, b] => format!("{a}.{b}.0"),
        [a] => format!("{a}.0.0"),
        _ => tag.trim_start_matches('v').to_owned(),
    }
}

const HIGHLIGHTS: usize = 4;

/// The first changes of the running version's own release.
pub async fn current_highlights() -> anyhow::Result<Option<ReleaseHighlights>> {
    let _consent = crate::legal_consent::network_permit().await?;
    in_time(async { Source::open()?.highlights(&current_package_version()).await }).await
}

/// Reads both kinds of notes: headed lists such as "**Voice commands** - Added…"
/// and nightly commit lists such as "f060bd85 Make setup shorter (#701)".
fn highlights(body: &str) -> Vec<String> {
    let start = body.to_lowercase().find("## what's new").unwrap_or(0);
    body[start..]
        .lines()
        .filter_map(|line| line.strip_prefix("- ").or_else(|| line.strip_prefix("* ")))
        .map(|line| {
            let line = line.trim();
            if let Some((title, _)) = line.strip_prefix("**").and_then(|rest| rest.split_once("**")) {
                return title.trim_end_matches(['.', ':']).to_owned();
            }
            let text = match line.split_once(' ') {
                Some((sha, rest)) if (7..=40).contains(&sha.len()) && sha.bytes().all(|byte| byte.is_ascii_hexdigit()) => rest,
                _ => line,
            };
            let text = match text.rsplit_once(" (#") {
                Some((text, number)) if number.strip_suffix(')').is_some_and(|number| number.bytes().all(|byte| byte.is_ascii_digit())) => text,
                _ => text,
            };
            text.replace(['`', '*'], "")
        })
        .filter(|item| !item.is_empty() && item.chars().count() <= 120)
        .take(HIGHLIGHTS)
        .collect()
}

/// An older release could not read what this version has saved.
#[cfg_attr(not(desktop), allow(dead_code))]
pub(crate) fn is_older_release(candidate: &str, current: &str) -> bool {
    match (parse_version(&normalize_version(candidate)), parse_version(&normalize_version(current))) {
        (Some(candidate), Some(current)) => candidate.core < current.core,
        _ => false,
    }
}

/// `true` for two spellings of one version, such as `v0.21.0` and `0.21.0`.
#[cfg_attr(not(desktop), allow(dead_code))]
pub(crate) fn same_version(left: &str, right: &str) -> bool {
    let normal = |version: &str| release_version(version).unwrap_or_else(|| normalize_version(version));
    normal(left) == normal(right)
}

fn is_newer(latest: &str, current: &str) -> bool {
    let latest = release_version(latest).unwrap_or_else(|| normalize_version(latest));
    let current = release_version(current).unwrap_or_else(|| normalize_version(current));
    let (Some(latest), Some(current)) = (parse_version(&latest), parse_version(&current)) else {
        return false;
    };

    match latest.core.cmp(&current.core) {
        std::cmp::Ordering::Greater => true,
        std::cmp::Ordering::Less => false,
        std::cmp::Ordering::Equal => match (&latest.prerelease, &current.prerelease) {
            (Some(_), None) => true,
            (None, Some(_)) => true,
            (Some(latest), Some(current)) => {
                compare_prerelease_parts(latest, current) == std::cmp::Ordering::Greater
            }
            _ => false,
        },
    }
}

fn should_offer_release(latest: &str, current: &str, require_newer: bool) -> bool {
    !require_newer || is_newer(latest, current)
}

fn current_update_target() -> UpdateTarget {
    #[cfg(all(target_os = "android", target_arch = "aarch64"))]
    return UpdateTarget::AndroidArm64;
    #[cfg(all(target_os = "android", target_arch = "x86_64"))]
    return UpdateTarget::AndroidX86_64;
    #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
    {
        return match crate::system::linux_updater::installation() {
            crate::system::linux_updater::Installation::Arch { .. } => UpdateTarget::LinuxArch,
            crate::system::linux_updater::Installation::AppImage { .. } => {
                UpdateTarget::LinuxAppImage
            }
            crate::system::linux_updater::Installation::Manual => UpdateTarget::LinuxDownload,
        };
    }
    #[cfg(windows)]
    {
        // Only the setup file leaves its uninstaller next to the app.
        let from_setup = std::env::current_exe().is_ok_and(|exe| exe.with_file_name("uninstall.exe").is_file());
        return if from_setup { UpdateTarget::Windows } else { UpdateTarget::WindowsMsi };
    }

    #[cfg(all(target_os = "macos", target_arch = "aarch64"))]
    {
        return UpdateTarget::MacOsAppleSilicon;
    }

    #[cfg(all(target_os = "macos", not(target_arch = "aarch64")))]
    {
        return UpdateTarget::MacOsIntel;
    }

    #[allow(unreachable_code)]
    UpdateTarget::Unsupported
}

fn select_release_asset_for_target(
    assets: &[GhAsset],
    target: UpdateTarget,
) -> Option<(&GhAsset, InstallMode)> {
    match target {
        UpdateTarget::AndroidArm64 | UpdateTarget::AndroidX86_64 => {
            let abi = if target == UpdateTarget::AndroidArm64 { "arm64-v8a" } else { "x86_64" };
            [abi, "universal"].into_iter().find_map(|abi| {
                let suffix = format!("_android_{abi}.apk");
                assets.iter().find(|asset| {
                    asset.name.strip_prefix("Verenu_")
                        .and_then(|name| name.strip_suffix(&suffix))
                        .is_some_and(|version| release_version(version).as_deref() == Some(version))
                }).map(|asset| (asset, InstallMode::Install))
            })
        }
        UpdateTarget::LinuxArch => assets
            .iter()
            .find(|asset| {
                asset.name.starts_with("verenu-")
                    && asset.name.ends_with("-x86_64.pkg.tar.zst")
                    && installer_version(&asset.name).is_some()
            })
            .map(|asset| (asset, InstallMode::Install)),
        UpdateTarget::LinuxAppImage | UpdateTarget::LinuxDownload => assets
            .iter()
            .find(|asset| {
                asset.name.starts_with("Verenu_") && asset.name.ends_with("_amd64.AppImage")
                    || asset.name.starts_with("Verenu_") && asset.name.ends_with("_x86_64.AppImage")
            })
            .map(|asset| {
                (
                    asset,
                    if target == UpdateTarget::LinuxAppImage {
                        InstallMode::Install
                    } else {
                        InstallMode::Download
                    },
                )
            }),
        UpdateTarget::Windows => select_windows_asset(assets),
        // A setup file would add a second copy next to the one from the MSI.
        UpdateTarget::WindowsMsi => find_asset_with_suffix(assets, ".msi").map(|asset| (asset, InstallMode::Download)),
        UpdateTarget::MacOsAppleSilicon => {
            select_macos_asset(assets, &["apple_silicon", "aarch64", "arm64"], &[])
        }
        UpdateTarget::MacOsIntel => select_macos_asset(
            assets,
            &["intel", "x64", "x86_64"],
            &["apple_silicon", "aarch64", "arm64"],
        ),
        UpdateTarget::Unsupported => None,
    }
}

fn select_windows_asset(assets: &[GhAsset]) -> Option<(&GhAsset, InstallMode)> {
    find_asset_with_suffix(assets, "-setup.exe")
        .or_else(|| find_asset_with_suffix(assets, ".msi"))
        .map(|asset| {
            let mode = if asset.name.to_ascii_lowercase().ends_with("-setup.exe") {
                InstallMode::Install
            } else {
                InstallMode::Download
            };
            (asset, mode)
        })
}

fn select_macos_asset<'a>(
    assets: &'a [GhAsset],
    arch_hints: &[&str],
    exclude_hints: &[&str],
) -> Option<(&'a GhAsset, InstallMode)> {
    find_asset_with_suffix_and_hints(assets, ".dmg", arch_hints)
        .or_else(|| {
            assets.iter().find(|asset| {
                let name = asset.name.to_ascii_lowercase();
                name.ends_with(".dmg")
                    && !exclude_hints
                        .iter()
                        .any(|hint| name.contains(&hint.to_ascii_lowercase()))
            })
        })
        .map(|asset| (asset, InstallMode::Download))
}

fn find_asset_with_suffix<'a>(assets: &'a [GhAsset], suffix: &str) -> Option<&'a GhAsset> {
    assets.iter().find(|asset| {
        asset
            .name
            .to_ascii_lowercase()
            .ends_with(&suffix.to_ascii_lowercase())
    })
}

fn find_asset_with_suffix_and_hints<'a>(
    assets: &'a [GhAsset],
    suffix: &str,
    hints: &[&str],
) -> Option<&'a GhAsset> {
    let suffix = suffix.to_ascii_lowercase();
    assets.iter().find(|asset| {
        let name = asset.name.to_ascii_lowercase();
        name.ends_with(&suffix)
            && hints
                .iter()
                .any(|hint| name.contains(&hint.to_ascii_lowercase()))
    })
}

#[cfg(test)]
mod tests {
    use super::{highlights, is_older_release, same_version};
    use super::{checksum_for_asset, select_compatible_release, update_status_error_message};
    use super::{
        find_asset_with_suffix, installer_version,
        is_authorized_release_asset_url, is_beta_version, is_newer, normalize_version,
        parse_prerelease_parts, release_version, select_release, select_release_asset_for_target,
        should_offer_release, GhAsset, GhRelease, InstallMode, UpdateChannel, UpdateTarget,
        VersionPart,
    };

    /// A GitHub on this computer. A release is its tag, its title, and the names of its files.
    /// One without files is a tag that was never released.
    type Releases = Vec<(String, String, Vec<String>)>;

    async fn github(latest: Option<&str>, releases: Releases) -> (super::Source, impl Fn() -> Vec<String>) {
        use crate::api::fetch::tests::{answer, server};
        let latest = latest.map(str::to_owned);
        let page = |releases: &[(String, String, Vec<String>)]| {
            let entries: String = releases.iter().map(|(tag, title, _)| format!("<entry><id>x</id><media:thumbnail height=\"1\" url=\"https://example.com\"/>\
                <link rel=\"alternate\" type=\"text/html\" href=\"https://github.com/Verenu/Verenu/releases/tag/{tag}\"/><title>{title}</title>\
                <content type=\"html\">&lt;h2&gt;What&#39;s New&lt;/h2&gt;&lt;ul&gt;&lt;li&gt;Notes of {tag}&lt;/li&gt;&lt;/ul&gt;</content></entry>\n")).collect();
            format!("<?xml version=\"1.0\"?><feed><link rel=\"alternate\" href=\"https://github.com/Verenu/Verenu/releases\"/><title>Releases</title>{entries}</feed>")
        };
        let (url, heads) = server(move |head| {
            // The test server turns what it was asked into small letters.
            let path = head.split_whitespace().nth(1).unwrap().strip_prefix("/file").unwrap();
            let ok = |body: String| answer("200 OK", "", body.len(), body.as_bytes());
            if path == "/releases/latest" {
                let Some(tag) = &latest else { return answer("404 Not Found", "", 0, b"") };
                return answer("302 Found", &format!("Location: https://github.com/Verenu/Verenu/releases/tag/{tag}\r\n"), 0, b"");
            }
            if let Some(after) = path.strip_prefix("/releases.atom") {
                let start = after.strip_prefix("?after=").map_or(0, |tag| releases.iter().position(|release| release.0.eq_ignore_ascii_case(tag)).unwrap() + 1);
                return ok(page(&releases[start..releases.len().min(start + 10)]));
            }
            let tag = path.strip_prefix("/releases/download/").and_then(|rest| rest.strip_suffix("/sha256sums.txt")).expect("only the checksums are read");
            match releases.iter().find(|release| release.0.eq_ignore_ascii_case(tag)) {
                Some((_, _, files)) if !files.is_empty() => ok(files.iter().map(|file| format!("{}  {file}\n", hash(file))).collect()),
                _ => answer("404 Not Found", "", 0, b""),
            }
        }).await;
        let asked = move || heads.lock().unwrap().drain(..).map(|head| head.split_whitespace().nth(1).unwrap()["/file/releases".len()..].to_owned()).collect();
        (super::Source { base: url, folder: None }, asked)
    }

    fn hash(file: &str) -> String { format!("{:064x}", file.len()) }

    fn nightly(day: u32, files: &[&str]) -> (String, String, Vec<String>) {
        let version = format!("0.21.0-nightly.{day}");
        (format!("Verenu-{version}"), format!("Verenu {version}"), files.iter().map(|end| format!("Verenu_{version}{end}")).collect())
    }

    const APPIMAGE: &str = "_amd64.AppImage";
    const APK: &str = "_android_arm64-v8a.apk";

    async fn offer(source: &super::Source, channel: UpdateChannel, target: UpdateTarget, current: &str) -> (Option<String>, Option<String>) {
        let found = source.find(channel, target, &|version| super::may_be_newer(version, current), false).await.unwrap();
        (found.newest, found.offer.map(|(asset, _)| asset.name))
    }

    #[tokio::test]
    async fn a_check_costs_one_request_when_there_is_nothing_new() {
        let (source, asked) = github(Some("v0.20.0"), vec![nightly(20261231, &[APPIMAGE]), nightly(20261230, &[APPIMAGE])]).await;
        let (newest, update) = offer(&source, UpdateChannel::Beta, UpdateTarget::LinuxAppImage, "0.21.0-nightly.20261231").await;
        assert_eq!((newest.as_deref(), update), (Some("0.21.0-nightly.20261231"), None));
        assert_eq!(asked(), [".atom"]);
        let (newest, update) = offer(&source, UpdateChannel::Stable, UpdateTarget::LinuxAppImage, "0.20.0").await;
        assert_eq!((newest.as_deref(), update), (Some("0.20.0"), None));
        assert_eq!(asked(), ["/latest"]);
    }

    #[tokio::test]
    async fn the_beta_channel_finds_the_newest_release_with_a_file_for_this_device() {
        let many = (0..9).map(|index| nightly(20261220 - index, &[]));
        let releases = [nightly(20261231, &[]), nightly(20261230, &[APK]), nightly(20261229, &[APPIMAGE, APK])].into_iter().chain(many).chain([nightly(20261201, &["_x64-setup.exe"])]).collect();
        let (source, asked) = github(None, releases).await;
        let current = "0.21.0-nightly.20261101";
        let (newest, update) = offer(&source, UpdateChannel::Beta, UpdateTarget::LinuxAppImage, current).await;
        // The tag without a release does not count.
        assert_eq!((newest.as_deref(), update.as_deref()), (Some("0.21.0-nightly.20261230"), Some("Verenu_0.21.0-nightly.20261229_amd64.AppImage")));
        assert_eq!(asked().len(), 4);
        let (_, update) = offer(&source, UpdateChannel::Beta, UpdateTarget::AndroidArm64, current).await;
        assert_eq!(update.as_deref(), Some("Verenu_0.21.0-nightly.20261230_android_arm64-v8a.apk"));
        let (_, update) = offer(&source, UpdateChannel::Beta, UpdateTarget::Windows, current).await;
        assert_eq!(update.as_deref(), Some("Verenu_0.21.0-nightly.20261201_x64-setup.exe"), "from the second page");
    }

    #[tokio::test]
    async fn a_release_counts_by_the_version_of_its_files() {
        // As v0.21.0 was: its tag looks stable, its title and its files say beta.
        let beta = ("v0.21.0".to_owned(), "Verenu 0.21.0-beta".to_owned(), vec!["Verenu_0.21.0-beta.1_amd64.AppImage".to_owned()]);
        let (source, _) = github(Some("v0.21.0"), vec![beta, nightly(20261231, &[APPIMAGE])]).await;
        assert_eq!(offer(&source, UpdateChannel::Stable, UpdateTarget::LinuxAppImage, "0.20.0").await.1, None);
        let newest = "0.21.0-nightly.20261231".to_owned();
        assert_eq!(offer(&source, UpdateChannel::Beta, UpdateTarget::LinuxAppImage, "0.21.0-nightly.20261230").await, (Some(newest.clone()), Some(format!("Verenu_{newest}{APPIMAGE}"))));
    }

    #[tokio::test]
    async fn android_stays_on_beta_until_a_stable_apk_exists() {
        let stable = |file: &str| ("Verenu-0.21.0".to_owned(), "Verenu 0.21.0".to_owned(), vec![format!("Verenu_0.21.0{file}")]);
        let beta = nightly(20261228, &[APK]);
        for (file, expected) in [(APPIMAGE, "Verenu_0.21.0-nightly.20261228_android_arm64-v8a.apk"), (APK, "Verenu_0.21.0_android_arm64-v8a.apk")] {
            let (source, _) = github(Some("Verenu-0.21.0"), vec![stable(file), beta.clone()]).await;
            assert_eq!(offer(&source, UpdateChannel::Stable, UpdateTarget::AndroidArm64, "0.21.0-nightly.20261227").await.1.as_deref(), Some(expected));
        }
        assert!(is_newer("0.21.0", "0.21.0-nightly.20261228"), "a nightly is offered the stable build of its version");
    }

    #[tokio::test]
    async fn an_install_reads_the_checksum_again_and_only_takes_the_current_offer() {
        let (source, asked) = github(None, vec![nightly(20261231, &[APPIMAGE]), nightly(20261230, &[APPIMAGE])]).await;
        let url = |day: u32| format!("https://github.com/Verenu/Verenu/releases/download/Verenu-0.21.0-nightly.{day}/Verenu_0.21.0-nightly.{day}_amd64.AppImage");
        let install = |url: String| { let source = &source; async move { super::verified(source, &url, UpdateChannel::Beta, UpdateTarget::LinuxAppImage).await } };
        offer(&source, UpdateChannel::Beta, UpdateTarget::LinuxAppImage, "0.20.0").await;
        asked();
        let name = "Verenu_0.21.0-nightly.20261231_amd64.AppImage";
        assert_eq!(install(url(20261231)).await.unwrap(), (name.to_owned(), hash(name)));
        assert_eq!(asked(), [".atom", "/download/verenu-0.21.0-nightly.20261231/sha256sums.txt"]);
        for other in [url(20261230), url(20261231).replace("Verenu/Verenu", "other/Verenu"), "http://192.168.1.2/Verenu.AppImage".to_owned()] {
            assert!(install(other).await.unwrap_err().to_string().starts_with("The update offer changed."));
        }
    }

    #[tokio::test]
    async fn a_limit_says_when_to_try_again() {
        use crate::api::fetch::tests::{answer, server};
        for status in ["429 Too Many Requests", "403 Forbidden"] {
            let (base, _) = server(move |_| answer(status, "Retry-After: 2400\r\n", 0, b"")).await;
            let source = super::Source { base, folder: None };
            for channel in [UpdateChannel::Beta, UpdateChannel::Stable] {
                let error = source.find(channel, UpdateTarget::LinuxAppImage, &|_| true, false).await.unwrap_err();
                let text = "Your network has asked GitHub too often. Try again in 40 minutes.";
                assert_eq!(crate::api::user_facing_error(&super::in_words(error)), text);
            }
        }
    }

    #[tokio::test]
    async fn the_notes_of_this_version_come_from_the_feed() {
        let (source, _) = github(None, vec![nightly(20261231, &[APPIMAGE]), nightly(20261230, &[APPIMAGE])]).await;
        let notes = source.highlights("0.21.0-nightly.20261230").await.unwrap().unwrap();
        assert_eq!(notes.items, ["Notes of Verenu-0.21.0-nightly.20261230"]);
        assert!(notes.url.ends_with("/releases/tag/Verenu-0.21.0-nightly.20261230"));
        assert!(source.highlights("0.21.0-nightly.20261229").await.unwrap().is_none());
    }

    #[test]
    fn notes_read_the_same_from_the_feed() {
        let notes = "<h1>Verenu</h1><ul><li>not this</li></ul><h2>What’s new in 1.2.0</h2><ul><li><strong>Voice commands</strong> - Added commands</li>\
            <li><a href=\"x\"><tt>f060bd8</tt></a> Make the <code>verenu</code> package start (<a href=\"x\">#701</a>)</li><li>Keep <strong>this</strong> line</li></ul>";
        assert_eq!(highlights(&super::notes_as_text(notes)), ["Voice commands", "Make the verenu package start", "Keep this line"]);
    }

    #[test]
    fn only_plain_tags_and_files_become_addresses() {
        let tag = |tag: &str| super::tag_in(&format!("https://github.com/Verenu/Verenu/releases/tag/{tag}"));
        assert_eq!(tag("v0.21.0").as_deref(), Some("v0.21.0"));
        for bad in ["", "..", "a/../b", "a%2f", "a?b", "a#b", "a b"] { assert_eq!(tag(bad), None, "{bad}"); }
        let sum = "a".repeat(64);
        let sums = format!("{sum}  Verenu_1.0.0_amd64.AppImage\n{sum} *good.exe\n{sum}  ../bad.exe\nshort  bad.exe\n{sum}  twice.exe\n{sum}  twice.exe\n");
        let files = super::listed_assets("v1.0.0", &sums);
        assert_eq!(files.iter().map(|file| file.name.as_str()).collect::<Vec<_>>(), ["Verenu_1.0.0_amd64.AppImage", "good.exe"]);
        assert!(files.iter().all(|file| is_authorized_release_asset_url(&file.browser_download_url) && file.sha256 == sum));
    }

    fn asset(name: &str) -> GhAsset {
        GhAsset {
            name: name.to_string(),
            browser_download_url: format!("https://example.invalid/{name}"),
            sha256: String::new(),
        }
    }

    fn official_asset(name: &str) -> GhAsset {
        let mut asset = asset(name);
        asset.browser_download_url =
            format!("https://github.com/Verenu/Verenu/releases/download/Verenu-1.0.0/{name}");
        asset
    }

    #[test]
    fn highlights_read_release_and_nightly_notes() {
        let release = "# Verenu 1.2.0\n\n- not this\n\n## What's new in 1.2.0\n\n### Speech\n\n- **Voice commands** - Added commands\n- **Paste in Chunks.** Added an option\n";
        assert_eq!(highlights(release), ["Voice commands", "Paste in Chunks"]);
        let nightly = "## What's New in 1.2.0-nightly\n- f060bd85 Make the `verenu` package start (#701)\n- decade of fixes\n";
        assert_eq!(highlights(nightly), ["Make the verenu package start", "decade of fixes"]);
        assert!(highlights("").is_empty());
    }

    #[test]
    fn an_older_release_is_recognized_across_channels() {
        assert!(is_older_release("0.20.0", "0.21.0-nightly.20261227.1"));
        assert!(!is_older_release("0.21.0", "0.21.0-beta.1"));
        assert!(!is_older_release("0.22.0", "0.21.0"));
        assert!(same_version("v0.21.0", "0.21.0"));
        assert!(!same_version("0.21.0-beta.1", "0.21.0"));
    }

    #[test]
    fn an_msi_install_is_offered_the_msi() {
        let asset = |name: &str| GhAsset { name: name.into(), browser_download_url: String::new(), sha256: String::new() };
        let assets = [asset("Verenu_1.0.0_x64-setup.exe"), asset("Verenu_1.0.0_x64_en-US.msi")];
        let (chosen, mode) = select_release_asset_for_target(&assets, UpdateTarget::WindowsMsi).unwrap();
        assert!(chosen.name.ends_with(".msi") && mode == InstallMode::Download);
        let (chosen, mode) = select_release_asset_for_target(&assets, UpdateTarget::Windows).unwrap();
        assert!(chosen.name.ends_with("-setup.exe") && mode == InstallMode::Install);
    }

    #[test]
    fn android_assets_use_exact_names_and_prefer_device_abi() {
        let assets = [
            asset("Verenu_0.21.0_android_universal.apk"),
            asset("Verenu_0.21.0_android_x86_64.apk"),
            asset("Verenu_0.21.0_android_arm64-v8a.apk"),
        ];
        for (target, index) in [(UpdateTarget::AndroidArm64, 2), (UpdateTarget::AndroidX86_64, 1)] {
            let (selected, mode) = select_release_asset_for_target(&assets, target).unwrap();
            assert_eq!(selected.name, assets[index].name);
            assert_eq!(mode, InstallMode::Install);
            assert_eq!(select_release_asset_for_target(&assets[..1], target).unwrap().0.name, assets[0].name);
        }
        for name in ["app-release.apk", "Verenu_0.21.0_arm64.apk", "Verenu_bad_android_universal.apk", "Verenu_0.21.0_android_arm64-v8a-debug.apk", "Verenu_0.21_android_arm64-v8a.apk"] {
            assert!(select_release_asset_for_target(&[asset(name)], UpdateTarget::AndroidArm64).is_none());
        }
        assert!(select_release_asset_for_target(&assets[1..2], UpdateTarget::AndroidArm64).is_none());
        assert_eq!(installer_version("Verenu_0.21.0-nightly.20261006_android_arm64-v8a.apk"), Some("0.21.0-nightly.20261006".into()));
    }

    #[test]
    fn android_ignores_desktop_only_releases_and_obeys_channels() {
        let make_release = |prerelease, name: &str| GhRelease {
            tag_name: if prerelease { "v0.21.0-nightly.20261006" } else { "v0.21.0" }.into(),
            name: None,
            prerelease, assets: vec![official_asset(name)],
        };
        let desktop = [make_release(false, "Verenu_9.0.0_x64-setup.exe")];
        assert!(select_compatible_release(&desktop, UpdateChannel::Stable, UpdateTarget::AndroidArm64).is_none());
        let releases = [
            make_release(true, "Verenu_0.21.0-nightly.20261006_android_arm64-v8a.apk"),
            make_release(false, "Verenu_0.21.0_android_arm64-v8a.apk"),
        ];
        assert_eq!(select_compatible_release(&releases, UpdateChannel::Beta, UpdateTarget::AndroidArm64).unwrap().1.name, releases[0].assets[0].name);
        assert_eq!(select_compatible_release(&releases, UpdateChannel::Stable, UpdateTarget::AndroidArm64).unwrap().1.name, releases[1].assets[0].name);
    }

    #[test]
    fn linux_assets_follow_installation_type_and_architecture() {
        let assets = [
            asset("Verenu_0.20.0_aarch64.AppImage"),
            asset("Verenu_0.20.0_amd64.AppImage"),
            asset("verenu-0.20.0-1-x86_64.pkg.tar.zst"),
        ];
        let arch = select_release_asset_for_target(&assets, UpdateTarget::LinuxArch).unwrap();
        assert_eq!(arch.0.name, "verenu-0.20.0-1-x86_64.pkg.tar.zst");
        assert_eq!(arch.1, InstallMode::Install);
        let portable =
            select_release_asset_for_target(&assets, UpdateTarget::LinuxAppImage).unwrap();
        assert_eq!(portable.0.name, "Verenu_0.20.0_amd64.AppImage");
        assert_eq!(portable.1, InstallMode::Install);
        assert_eq!(
            select_release_asset_for_target(&assets, UpdateTarget::LinuxDownload)
                .unwrap()
                .1,
            InstallMode::Download
        );
        assert!(
            select_release_asset_for_target(&assets[..1], UpdateTarget::LinuxAppImage).is_none()
        );
        assert!(select_release_asset_for_target(&assets[..2], UpdateTarget::LinuxArch).is_none());
    }

    #[test]
    fn arch_package_versions_preserve_nightly_ordering() {
        assert_eq!(
            installer_version("verenu-0.20.0_nightly.20261005-1-x86_64.pkg.tar.zst"),
            Some("0.20.0-nightly.20261005".into())
        );
        assert_eq!(
            installer_version("verenu-0.20.0_nightly.20261005.1-1-x86_64.pkg.tar.zst"),
            Some("0.20.0-nightly.20261005.1".into())
        );
        assert_eq!(
            installer_version("verenu-0.20.0-beta.1-2-x86_64.pkg.tar.zst"),
            Some("0.20.0-beta.1".into())
        );
        assert_eq!(
            installer_version("verenu-0.20.0-0-x86_64.pkg.tar.zst"),
            None
        );
        assert_eq!(
            installer_version("verenu-0.20.0-1-aarch64.pkg.tar.zst"),
            None
        );
        assert_eq!(
            installer_version("Verenu_0.20.0-nightly.20261005_amd64.AppImage"),
            Some("0.20.0-nightly.20261005".into())
        );
    }

    #[test]
    fn compatible_release_ignores_incomplete_newer_and_unsafe_releases() {
        let mut newest = release("Verenu-0.99.0");
        newest.assets = vec![official_asset("Verenu_0.99.0_x64-setup.exe")];
        let mut linux = release("Verenu-0.20.1");
        linux.assets = vec![official_asset("Verenu_0.20.1_amd64.AppImage")];
        let mut unsafe_release = release("Verenu-9.0.0");
        unsafe_release.assets = vec![asset("Verenu_9.0.0_amd64.AppImage")];
        let releases = [newest, linux, unsafe_release];
        let (_, selected, _) = select_compatible_release(
            &releases,
            UpdateChannel::Stable,
            UpdateTarget::LinuxAppImage,
        )
        .unwrap();
        assert_eq!(selected.name, "Verenu_0.20.1_amd64.AppImage");
        assert!(select_compatible_release(
            &releases,
            UpdateChannel::Beta,
            UpdateTarget::LinuxAppImage
        )
        .is_none());
    }

    #[test]
    fn compatible_release_prefers_latest_endpoint_on_equal_installer_versions() {
        let mut latest = release("Verenu-0.20.0");
        latest.assets = vec![official_asset("verenu-0.20.0-2-x86_64.pkg.tar.zst")];
        let mut older_page_entry = release("Verenu-0.20.0");
        older_page_entry.assets = vec![official_asset("verenu-0.20.0-1-x86_64.pkg.tar.zst")];
        let releases = [latest, older_page_entry];

        let (_, selected, _) =
            select_compatible_release(&releases, UpdateChannel::Stable, UpdateTarget::LinuxArch)
                .unwrap();

        assert_eq!(selected.name, "verenu-0.20.0-2-x86_64.pkg.tar.zst");
    }

    #[test]
    fn github_update_errors_use_resource_neutral_messages_without_provider_key_claims() {
        for (status, expected) in [
            (
                401,
                "GitHub could not provide the requested update resource",
            ),
            (
                403,
                "GitHub could not provide the requested update resource",
            ),
            (429, "GitHub is limiting update requests"),
            (503, "GitHub's update service is temporarily unavailable"),
        ] {
            let message = update_status_error_message(status);
            assert!(message.contains(expected));
            assert!(!message.contains("metadata"));
            assert!(!message.to_ascii_lowercase().contains("api key"));
            assert!(!message.contains("provider"));
        }
    }

    #[test]
    fn checksum_manifest_requires_one_exact_valid_entry() {
        let hash = "a".repeat(64);
        let name = "Verenu_0.20.0_amd64.AppImage";
        assert_eq!(
            checksum_for_asset(&format!("{hash}  {name}\n"), name),
            Some(hash.clone())
        );
        assert_eq!(
            checksum_for_asset(&format!("{hash} *{name}\r\n"), name),
            Some(hash.clone())
        );
        let uppercase_hash = "A".repeat(64);
        assert_eq!(
            checksum_for_asset(&format!("{uppercase_hash}  {name}\n"), name),
            Some(hash.clone())
        );
        assert!(checksum_for_asset(&format!("{hash}  {name}.bad\n"), name).is_none());
        assert!(checksum_for_asset(&format!("{hash}  {name}\n{hash}  {name}\n"), name).is_none());
        assert!(checksum_for_asset(&format!("invalid  {name}\n"), name).is_none());
    }

    fn release(tag_name: &str) -> GhRelease { release_with_prerelease(tag_name, false) }

    fn release_with_prerelease(
        tag_name: &str,
        prerelease: bool,
    ) -> GhRelease {
        let assets = release_version(tag_name)
            .map(|version| vec![asset(&format!("Verenu_{version}_x64-setup.exe"))])
            .unwrap_or_default();
        GhRelease {
            tag_name: tag_name.to_string(),
            name: Some(tag_name.to_string()),
            prerelease,
            assets,
        }
    }

    fn release_with_name(
        tag_name: &str,
        name: &str,
        prerelease: bool,
    ) -> GhRelease {
        let mut release = release_with_prerelease(tag_name, prerelease);
        release.name = Some(name.to_string());
        release
    }

    #[test]
    fn release_channels_follow_the_prerelease_mark() {
        let releases = [
            release("Verenu-0.15.0"),
            release_with_prerelease("Verenu-0.15.1-beta", true),
        ];

        assert_eq!(
            select_release(&releases, UpdateChannel::Stable)
                .expect("stable release")
                .tag_name,
            "Verenu-0.15.0"
        );
        assert_eq!(
            select_release(&releases, UpdateChannel::Beta)
                .expect("beta release")
                .tag_name,
            "Verenu-0.15.1-beta"
        );
    }

    #[test]
    fn release_channel_picks_the_highest_version() {
        let releases = [
            release_with_prerelease("Verenu-0.15.1-beta", true),
            release_with_prerelease("Verenu-0.16.0-beta", true),
            release("Verenu-9.0.0"),
        ];

        assert_eq!(
            select_release(&releases, UpdateChannel::Beta)
                .expect("highest beta release")
                .tag_name,
            "Verenu-0.16.0-beta"
        );
    }

    #[test]
    fn non_prerelease_beta_tags_are_selected_for_beta_channel() {
        let release = release_with_prerelease("Verenu-0.16.2-beta", false);
        assert_eq!(
            select_release(&[release], UpdateChannel::Beta)
                .expect("beta tag release")
                .tag_name,
            "Verenu-0.16.2-beta"
        );
    }

    #[test]
    fn beta_suffixes_are_not_selected_for_stable_channel() {
        let releases = [
            release_with_prerelease("Verenu-0.99.0-beta", false),
            release_with_prerelease("Verenu-0.16.0", false),
        ];
        assert_eq!(
            select_release(&releases, UpdateChannel::Stable)
                .expect("stable release")
                .tag_name,
            "Verenu-0.16.0"
        );
    }

    #[test]
    fn stable_channel_accepts_a_non_prerelease_release_with_a_stale_beta_tag() {
        let release = release_with_name(
            "Verenu-0.18.0-beta",
            "Verenu 0.18.0 - Colors!",
            false,
        );

        assert_eq!(
            select_release(&[release], UpdateChannel::Stable)
                .expect("stable release with legacy tag")
                .tag_name,
            "Verenu-0.18.0-beta"
        );

        let release = release_with_name(
            "Verenu-0.18.0-beta",
            "Verenu 0.18.0 - Colors!",
            false,
        );
        assert_eq!(
            select_release(&[release], UpdateChannel::Beta)
                .expect("beta-compatible release with legacy tag")
                .tag_name,
            "Verenu-0.18.0-beta"
        );
    }

    #[test]
    fn explicitly_named_beta_releases_stay_out_of_stable_channel() {
        let release =
            release_with_name("Verenu-0.15.0-beta", "Verenu 0.15.0 beta", false);

        assert!(select_release(&[release], UpdateChannel::Stable).is_none());
    }

    #[test]
    fn explicitly_named_beta_releases_are_selected_for_beta_channel() {
        let release = release_with_name("Verenu-0.15.0", "Verenu 0.15.0 beta", false);

        assert_eq!(
            select_release(&[release], UpdateChannel::Beta)
                .expect("beta release")
                .tag_name,
            "Verenu-0.15.0"
        );
    }

    #[test]
    fn installer_filename_version_ignores_stale_release_tag() {
        let release = release_with_name(
            "Verenu-0.18.0-beta",
            "Verenu 0.18.0 - Colors!",
            false,
        );
        let installer = "Verenu_0.18.0_x64-setup.exe";

        assert_eq!(installer_version(installer), Some("0.18.0".into()));
        assert!(!is_newer("0.18.0", "0.18.0"));
        assert_eq!(release.assets[0].name, "Verenu_0.18.0-beta_x64-setup.exe");

        let mut release = release;
        release.assets = vec![asset(installer)];
        assert_eq!(
            select_release(&[release], UpdateChannel::Stable)
                .expect("stable release")
                .assets[0]
                .name,
            installer
        );
    }

    #[test]
    fn release_selection_uses_installer_version_over_release_tag() {
        let mut current_release = release("Verenu-0.17.0");
        current_release.assets = vec![asset("Verenu_0.18.0_x64-setup.exe")];
        let other = release("Verenu-0.17.5");

        assert_eq!(
            select_release(&[current_release, other], UpdateChannel::Stable)
                .expect("stable release")
                .tag_name,
            "Verenu-0.17.0"
        );
    }

    #[test]
    fn malformed_release_tags_are_not_selected() {
        let releases = [
            release("Verenu-013.0"),
            release("Verenu-0.12.1"),
        ];

        assert_eq!(
            select_release(&releases, UpdateChannel::Stable)
                .expect("valid stable release")
                .tag_name,
            "Verenu-0.12.1"
        );
        assert_eq!(release_version("Verenu-013.0-beta"), None);
        assert_eq!(
            release_version("Verenu-0.15.1-beta"),
            Some("0.15.1-beta".into())
        );
    }

    #[test]
    fn numeric_prerelease_suffixes_are_accepted() {
        assert_eq!(
            release_version("Verenu-0.15.1-beta.1"),
            Some("0.15.1-beta.1".into())
        );
        assert_eq!(
            release_version("Verenu-0.15.1-beta2"),
            Some("0.15.1-beta2".into())
        );
        assert_eq!(
            release_version("Verenu-0.15.1-rc1"),
            Some("0.15.1-rc1".into())
        );
        assert_eq!(
            release_version("Verenu-0.15.1+build.2"),
            Some("0.15.1+build.2".into())
        );
    }

    #[test]
    fn numeric_suffixes_cannot_fill_missing_patch_versions() {
        assert_eq!(release_version("Verenu-1.0-beta.2"), None);
        assert_eq!(release_version("v2.0-rc1"), None);
    }

    #[test]
    fn equal_normalized_versions_keep_the_newest_release_first() {
        let releases = [
            release_with_prerelease("Verenu-0.15.1-beta.2", true),
            release_with_prerelease("Verenu-0.15.1-beta.1", true),
        ];

        assert_eq!(
            select_release(&releases, UpdateChannel::Beta)
                .expect("beta release")
                .tag_name,
            "Verenu-0.15.1-beta.2"
        );
    }

    #[test]
    fn normalize_version_extracts_numeric_triplet() {
        assert_eq!(normalize_version("vVerenu-0.5.0-beta"), "0.5.0");
        assert_eq!(normalize_version("v1.2"), "1.2.0");
        assert_eq!(normalize_version("release-7"), "7.0.0");
    }

    #[test]
    fn newer_version_uses_normalized_comparison() {
        assert!(is_newer("v0.15.0", "0.14.1"));
        assert!(!is_newer("v0.14.1", "0.14.1"));
        assert!(!is_newer("0.14.0", "0.14.1"));
    }

    #[test]
    fn reinstall_mode_offers_the_selected_channel_even_when_versions_match() {
        assert!(!should_offer_release("0.16.0", "0.16.0", true));
        assert!(should_offer_release("0.16.0", "0.16.0", false));
        assert!(should_offer_release("0.16.1", "0.16.0", true));
    }

    #[test]
    fn dated_nightly_versions_compare_by_date() {
        assert!(is_newer("0.16.0-nightly.20260814.1", "0.16.0-nightly.20260814"));
        assert!(is_newer("0.16.0-nightly.20260814.2", "0.16.0-nightly.20260814.1"));
        assert!(is_newer("0.16.0-nightly.20260815", "0.16.0-nightly.20260814.2"));
        assert!(!is_newer(
            "0.16.0-nightly.20260814",
            "0.16.0-nightly.20260814"
        ));
        assert!(is_newer(
            "0.16.0-nightly.20260815",
            "0.16.0-nightly.20260814"
        ));
        assert!(!is_newer(
            "0.16.0-nightly.20260814",
            "0.16.0-nightly.20260815"
        ));
        assert!(is_newer("0.16.0-nightly.20260814", "0.16.0"));
        assert!(should_offer_release(
            "0.16.0-nightly.20260814",
            "0.16.0",
            true
        ));
        assert!(is_newer(
            "0.16.1-nightly.20260814",
            "0.16.0-nightly.20260815"
        ));
    }

    #[test]
    fn stable_release_supersedes_same_core_prerelease() {
        assert!(is_newer("0.16.2", "0.16.2-beta.1"));
        assert!(is_newer("0.16.2-beta.1", "0.16.2"));
    }

    #[test]
    fn beta_version_detection_covers_current_release_names() {
        assert!(is_beta_version("0.16.0-nightly.20260814"));
        assert!(is_beta_version("0.16.0-beta"));
        assert!(is_beta_version("Verenu-0.16.0-dev"));
        assert!(!is_beta_version("0.16.0"));
    }

    #[test]
    fn oversized_numeric_prerelease_identifiers_are_retained() {
        assert_eq!(
            parse_prerelease_parts("beta.18446744073709551616"),
            vec![
                VersionPart::Text("beta".into()),
                VersionPart::Text("18446744073709551616".into()),
            ]
        );
    }

    #[test]
    fn windows_prefers_nsis_setup_then_offers_msi_as_download() {
        let assets = [
            asset("Verenu_0.15.0_x64_en-US.msi"),
            asset("Verenu_0.15.0_x64-setup.exe"),
        ];
        let selected =
            select_release_asset_for_target(&assets, UpdateTarget::Windows).expect("windows asset");
        assert_eq!(selected.0.name, "Verenu_0.15.0_x64-setup.exe");
        assert_eq!(selected.1, InstallMode::Install);

        let fallback_assets = [asset("Verenu_0.15.0_x64_en-US.msi")];
        let fallback = select_release_asset_for_target(&fallback_assets, UpdateTarget::Windows)
            .expect("windows msi fallback");
        assert_eq!(fallback.0.name, "Verenu_0.15.0_x64_en-US.msi");
        assert_eq!(fallback.1, InstallMode::Download);
    }

    #[test]
    fn windows_does_not_try_to_silently_install_an_arbitrary_exe() {
        let assets = [
            asset("Verenu-portable.exe"),
            asset("Verenu_0.15.0_x64_en-US.msi"),
        ];
        let selected = select_release_asset_for_target(&assets, UpdateTarget::Windows)
            .expect("MSI download fallback");
        assert_eq!(selected.0.name, "Verenu_0.15.0_x64_en-US.msi");
        assert_eq!(selected.1, InstallMode::Download);
    }

    #[test]
    fn macos_apple_silicon_prefers_matching_dmg() {
        let assets = [
            asset("Verenu_0.15.0_Intel.dmg"),
            asset("Verenu_0.15.0_Apple_Silicon.dmg"),
        ];
        let selected = select_release_asset_for_target(&assets, UpdateTarget::MacOsAppleSilicon)
            .expect("arm dmg");
        assert_eq!(selected.0.name, "Verenu_0.15.0_Apple_Silicon.dmg");
        assert_eq!(selected.1, InstallMode::Download);
    }

    #[test]
    fn macos_intel_prefers_matching_dmg() {
        let assets = [
            asset("Verenu_0.15.0_Apple_Silicon.dmg"),
            asset("Verenu_0.15.0_Intel.dmg"),
        ];
        let selected =
            select_release_asset_for_target(&assets, UpdateTarget::MacOsIntel).expect("intel dmg");
        assert_eq!(selected.0.name, "Verenu_0.15.0_Intel.dmg");
    }

    #[test]
    fn macos_falls_back_to_any_dmg() {
        let assets = [asset("Verenu_0.15.0.dmg")];
        let selected = select_release_asset_for_target(&assets, UpdateTarget::MacOsIntel)
            .expect("generic dmg");
        assert_eq!(selected.0.name, "Verenu_0.15.0.dmg");
    }

    #[test]
    fn macos_intel_does_not_fall_back_to_apple_silicon_dmg() {
        let assets = [asset("Verenu_0.15.0_Apple_Silicon.dmg")];
        assert!(
            select_release_asset_for_target(&assets, UpdateTarget::MacOsIntel).is_none(),
            "Intel must not install an Apple Silicon-only DMG"
        );
    }

    #[test]
    fn macos_apple_silicon_falls_back_to_intel_dmg() {
        let assets = [asset("Verenu_0.15.0_Intel.dmg")];
        let selected = select_release_asset_for_target(&assets, UpdateTarget::MacOsAppleSilicon)
            .expect("rosetta fallback");
        assert_eq!(selected.0.name, "Verenu_0.15.0_Intel.dmg");
    }

    #[test]
    fn authorized_url_accepts_official_release_assets() {
        assert!(is_authorized_release_asset_url(
            "https://github.com/Verenu/Verenu/releases/download/Verenu-0.18.0-beta/Verenu_0.18.0_x64-setup.exe"
        ));
        assert!(is_authorized_release_asset_url(
            "https://github.com/Verenu/Verenu/releases/download/v0.15.0/Verenu_0.15.0_x64-setup.exe"
        ));
        assert!(is_authorized_release_asset_url(
            "https://github.com/verenu/verenu/releases/download/v0.15.0/Verenu_0.15.0_Apple_Silicon.dmg"
        ));
    }

    #[test]
    fn authorized_url_rejects_bypasses_and_foreign_hosts() {
        let bad = [
            "http://github.com/Verenu/Verenu/releases/download/v1/a.exe",
            "https://evil.com/Verenu/Verenu/releases/download/v1/a.exe",
            "https://github.com/attacker/repo/releases/download/v1/a.exe",
            "https://github.com/Verenu/Verenu/releases/download/../../attacker/repo/releases/download/v1/a.exe",
            "https://github.com/Verenu/Verenu/releases/download/%2e%2e/a.exe",
            "https://github.com/Verenu/Verenu/releases/download/v1/%2fa.exe",
            "https://github.com/Verenu/Verenu/releases/download/..%2f..%2fattacker/a.exe",
            "https://github.com/Verenu/Verenu/releases/download/..%5c..%5cattacker%5crepo/a.exe",
            "https://github.com/Verenu/Verenu/releases/download/v1",
            "https://github.com/Verenu/Verenu/blob/main/releases/download/v1/a.exe",
        ];
        for url in bad {
            assert!(
                !is_authorized_release_asset_url(url),
                "should reject: {url}"
            );
        }
    }

    #[test]
    fn path_segments_preserve_percent_encoding() {
        let parsed =
            reqwest::Url::parse("https://github.com/o/r/releases/download/v1/..%2f..%5cx%2e%2e")
                .unwrap();
        let segments: Vec<&str> = parsed.path_segments().unwrap().collect();
        assert_eq!(segments.last().copied(), Some("..%2f..%5cx%2e%2e"));
    }

    #[test]
    fn unsupported_target_skips_updates() {
        let assets = [asset("Verenu_0.15.0_x64-setup.exe")];
        assert!(select_release_asset_for_target(&assets, UpdateTarget::Unsupported).is_none());
    }

    #[test]
    fn suffix_match_is_case_insensitive() {
        let assets = [asset("Verenu_0.15.0_X64-SETUP.EXE")];
        assert_eq!(
            find_asset_with_suffix(&assets, ".exe")
                .expect("case insensitive match")
                .name,
            "Verenu_0.15.0_X64-SETUP.EXE"
        );
    }
}
