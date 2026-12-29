use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};

use super::client::GzipJsonError;
use super::fetch::Copy;
use serde::{Deserialize, Serialize};

const UNREADABLE_UPDATE_DATA: &str =
    "GitHub returned update data Verenu could not read. Try again later.";

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    target_commitish: String,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    body: Option<String>,
    assets: Vec<GhAsset>,
}

/// What a release changed, short enough for a small card.
#[derive(Debug, PartialEq, Eq, Serialize)]
pub struct ReleaseHighlights {
    items: Vec<String>,
    url: String,
}

#[derive(Clone, Debug, Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    #[serde(default)]
    digest: Option<String>,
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

impl UpdateChannel {
    fn target_branch(self) -> &'static str {
        "master"
    }
}

const RELEASE_REPO: &str = "Verenu/Verenu";

pub(crate) fn request_error(error: reqwest::Error) -> anyhow::Error {
    anyhow::anyhow!(request_error_message(&error))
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

pub async fn check(channel: UpdateChannel) -> anyhow::Result<Option<UpdateInfo>> {
    check_repo(RELEASE_REPO, channel, true).await
}

pub async fn latest_installable(channel: UpdateChannel) -> anyhow::Result<Option<UpdateInfo>> {
    check_repo(RELEASE_REPO, channel, false).await
}

/// Whether the stable channel has a build for this device. Desktop always does.
/// Android starts with nightly builds only, so it asks GitHub.
pub async fn stable_available() -> anyhow::Result<bool> {
    let target = tokio::task::spawn_blocking(current_update_target).await?;
    if !is_android(target) {
        return Ok(true);
    }
    let has_stable = |releases: &[GhRelease]| select_compatible_release(releases, UpdateChannel::Stable, target).is_some();
    Ok(has_stable(&fetch_releases(RELEASE_REPO, UpdateChannel::Stable, has_stable).await?))
}

fn is_android(target: UpdateTarget) -> bool {
    matches!(target, UpdateTarget::AndroidArm64 | UpdateTarget::AndroidX86_64)
}

/// Keeps Android on beta until the first stable APK is published. From then on,
/// installed builds follow the user's choice without needing an update first.
fn effective_channel(
    releases: &[GhRelease],
    channel: UpdateChannel,
    target: UpdateTarget,
) -> UpdateChannel {
    if is_android(target) && select_compatible_release(releases, channel, target).is_none() {
        return UpdateChannel::Beta;
    }
    channel
}

async fn check_repo(
    repo: &str,
    channel: UpdateChannel,
    require_newer: bool,
) -> anyhow::Result<Option<UpdateInfo>> {
    let target = tokio::task::spawn_blocking(current_update_target).await?;
    let releases = fetch_releases(repo, channel, has_installer(channel, target)).await?;
    let channel = effective_channel(&releases, channel, target);
    let Some((_, asset, install_mode)) = select_compatible_release(&releases, channel, target)
    else {
        if is_android(target) {
            return Ok(None);
        }
        return Err(anyhow::anyhow!("No compatible Verenu installer is published for this device on the selected update channel. Try again later or check the release page."));
    };
    let display_version = installer_version(&asset.name).expect("selected installer version");
    #[cfg(target_os = "macos")]
    let install_mode = if tokio::task::spawn_blocking(crate::system::mac_updater::can_replace_app).await? {
        InstallMode::Install
    } else {
        install_mode
    };
    if !should_offer_release(&display_version, &current_package_version(), require_newer) {
        return Ok(None);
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
    Ok(Some(UpdateInfo {
        version: display_version,
        download_url: asset.browser_download_url.clone(),
        asset_name: asset.name.clone(),
        install_mode,
        install_hint,
    }))
}

/// Release lists stay in memory only. Installing trusts the checksums in them.
static LISTS: Mutex<BTreeMap<String, Copy>> = Mutex::new(BTreeMap::new());

/// `None` means that GitHub has no such page.
async fn fetch_release_data<T: serde::de::DeserializeOwned>(url: &str) -> anyhow::Result<Option<T>> {
    let lists = || LISTS.lock().unwrap_or_else(PoisonError::into_inner);
    let known = lists().get(url).cloned();
    let request = tokio::time::timeout(std::time::Duration::from_secs(120), super::fetch::newest(url, known));
    let Ok(answer) = request.await else { anyhow::bail!(update_status_error_message(408)) };
    match answer.and_then(|copy| Ok((copy.json()?, copy))) {
        Ok((data, copy)) => {
            lists().insert(url.to_owned(), copy);
            Ok(Some(data))
        }
        Err(GzipJsonError::Request(error)) if error.status() == Some(reqwest::StatusCode::NOT_FOUND) => Ok(None),
        Err(GzipJsonError::Request(error)) => Err(request_error(error)),
        Err(GzipJsonError::Decode(_)) => Err(anyhow::anyhow!(UNREADABLE_UPDATE_DATA)),
    }
}

/// The newest releases. Ten of them nearly always hold the answer in a fifth of the bytes, so
/// the long list is only fetched when `enough` says no.
async fn fetch_releases(repo: &str, channel: UpdateChannel, enough: impl Fn(&[GhRelease]) -> bool) -> anyhow::Result<Vec<GhRelease>> {
    let _consent = crate::legal_consent::network_permit().await?;
    fetch_releases_from(&format!("https://api.github.com/repos/{repo}/releases"), channel, enough).await
}

async fn fetch_releases_from(url: &str, channel: UpdateChannel, enough: impl Fn(&[GhRelease]) -> bool) -> anyhow::Result<Vec<GhRelease>> {
    let mut count = 10;
    loop {
        let list: Option<Vec<GhRelease>> = fetch_release_data(&format!("{url}?per_page={count}")).await?;
        let mut releases = list.ok_or_else(|| anyhow::anyhow!("The Verenu release repository is unavailable. Try again later."))?;
        let whole = count == 100 || releases.len() < count;
        if channel == UpdateChannel::Stable && needs_latest_stable_fallback(&releases) {
            if let Some(latest) = fetch_release_data(&format!("{url}/latest")).await? { releases.insert(0, latest); }
        }
        if whole || enough(&releases) { return Ok(releases); }
        count = 100;
    }
}

/// Whether the list holds an installer for this device.
fn has_installer(channel: UpdateChannel, target: UpdateTarget) -> impl Fn(&[GhRelease]) -> bool {
    move |releases| select_compatible_release(releases, effective_channel(releases, channel, target), target).is_some()
}

fn needs_latest_stable_fallback(releases: &[GhRelease]) -> bool {
    releases
        .first()
        .map(|release| release.draft || !release_matches_channel(release, UpdateChannel::Stable))
        .unwrap_or(true)
}

fn select_compatible_release(
    releases: &[GhRelease],
    channel: UpdateChannel,
    target: UpdateTarget,
) -> Option<(&GhRelease, &GhAsset, InstallMode)> {
    releases
        .iter()
        .enumerate()
        .filter(|(_, release)| !release.draft && release_matches_channel(release, channel))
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

pub async fn resolve_verified_download(
    url: &str,
    channel: UpdateChannel,
) -> anyhow::Result<(String, String)> {
    let target = tokio::task::spawn_blocking(current_update_target).await?;
    let releases = fetch_releases(RELEASE_REPO, channel, has_installer(channel, target)).await?;
    let channel = effective_channel(&releases, channel, target);
    let (release, asset, _) =
        select_compatible_release(&releases, channel, target).ok_or_else(|| {
            anyhow::anyhow!("No compatible release is available. Check for updates again.")
        })?;
    anyhow::ensure!(
        asset.browser_download_url == url,
        "The update offer changed. Check for updates again before installing."
    );
    if let Some(digest) = asset.digest.as_deref() {
        let hash = digest
            .strip_prefix("sha256:")
            .filter(|hash| valid_sha256(hash))
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "The release has an invalid SHA256 digest. Installation was blocked."
                )
            })?;
        return Ok((asset.name.clone(), hash.to_ascii_lowercase()));
    }
    let sums = release
        .assets
        .iter()
        .find(|asset| asset.name == "SHA256SUMS.txt")
        .filter(|asset| is_authorized_release_asset_url(&asset.browser_download_url))
        .ok_or_else(|| {
            anyhow::anyhow!(
                "This release has no SHA256 verification metadata. Installation was blocked."
            )
        })?;
    let _consent = crate::legal_consent::network_permit().await?;
    let mut response = super::client::get()
        .get(&sums.browser_download_url)
        .send()
        .await
        .map_err(request_error)?
        .error_for_status()
        .map_err(request_error)?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(request_error)? {
        anyhow::ensure!(
            bytes.len() + chunk.len() <= 128 * 1024,
            "Release checksum file is too large"
        );
        bytes.extend_from_slice(&chunk);
    }
    let hash = checksum_for_asset(std::str::from_utf8(&bytes)?, &asset.name).ok_or_else(|| {
        anyhow::anyhow!(
            "The release checksum file does not contain one valid checksum for this installer."
        )
    })?;
    Ok((asset.name.clone(), hash))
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
        .filter(|(_, release)| !release.draft && release_matches_channel(release, channel))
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
    let target_is_branch = release
        .target_commitish
        .eq_ignore_ascii_case(channel.target_branch());
    let target_is_sha = is_commit_sha(&release.target_commitish);
    let beta_tag = is_beta_release_tag(&release.tag_name);
    let beta_name = release_is_explicitly_beta(release);
    let legacy_beta_branch = release.target_commitish.eq_ignore_ascii_case("dev");

    match channel {
        UpdateChannel::Beta => {
            (release.prerelease || beta_tag || beta_name)
                && (target_is_branch || target_is_sha || legacy_beta_branch)
        }
        UpdateChannel::Stable => {
            !release.prerelease
                && !beta_name
                && !legacy_beta_branch
                && (target_is_branch || target_is_sha)
        }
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

fn is_commit_sha(value: &str) -> bool {
    value.len() == 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn release_version(tag: &str) -> Option<String> {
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
    let current = current_package_version();
    let is_current = |release: &&GhRelease| !release.draft && release.assets.iter().filter_map(|asset| installer_version(&asset.name)).any(|version| same_version(&version, &current));
    let releases = fetch_releases(RELEASE_REPO, UpdateChannel::Beta, |releases| releases.iter().any(|release| is_current(&release))).await?;
    Ok(releases
        .iter()
        .find(is_current)
        .map(|release| ReleaseHighlights {
            items: highlights(release.body.as_deref().unwrap_or_default()),
            url: format!("https://github.com/{RELEASE_REPO}/releases/tag/{}", release.tag_name),
        }))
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
        effective_channel, find_asset_with_suffix, installer_version,
        is_authorized_release_asset_url, is_beta_version, is_newer, normalize_version,
        parse_prerelease_parts, release_version, select_release, select_release_asset_for_target,
        should_offer_release, GhAsset, GhRelease, InstallMode, UpdateChannel, UpdateTarget,
        VersionPart,
    };

    #[tokio::test]
    async fn corrupt_gzip_release_list_reports_unreadable_data() {
        use crate::api::client::test_server::serve_once;
        let (url, _request) = serve_once(Some("gzip"), b"not gzip".to_vec()).await;

        let error = super::fetch_release_data::<Vec<GhRelease>>(&url).await.err().unwrap();

        assert_eq!(error.to_string(), super::UNREADABLE_UPDATE_DATA);
    }

    #[tokio::test]
    async fn an_update_check_reads_a_short_list_and_only_once() {
        use crate::api::client::test_server::gzip;
        use crate::api::fetch::tests::{answer, server};
        let (url, heads) = server(|head| {
            let count = if head.contains("per_page=100") { 60 } else { 10 };
            let nightly = |index| format!(r#"{{"tag_name":"n{index}","name":"nightly","prerelease":true,"target_commitish":"master","assets":[]}}"#);
            let stable = r#"{"tag_name":"v1.2.3","target_commitish":"master","assets":[]}"#;
            let body = if head.contains("/latest") { stable.into() } else { format!("[{}]", (0..count).map(nightly).collect::<Vec<_>>().join(",")) };
            if head.contains("if-none-match: \"same\"") { return answer("304 Not Modified", "", 0, b""); }
            let body = gzip(body.as_bytes());
            answer("200 OK", "ETag: \"same\"\r\nContent-Encoding: gzip\r\n", body.len(), &body)
        }).await;
        let asked = || heads.lock().unwrap().drain(..).map(|head| head.lines().next().unwrap().to_owned() + if head.contains("if-none-match") { " again" } else { "" }).collect::<Vec<_>>();
        let fetch = |channel, wanted: usize| super::fetch_releases_from(&url, channel, move |releases| releases.len() >= wanted);

        assert_eq!(fetch(UpdateChannel::Beta, 1).await.unwrap().len(), 10);
        assert_eq!(asked(), ["get /file?per_page=10 http/1.1"]);
        assert_eq!(fetch(UpdateChannel::Beta, 1).await.unwrap().len(), 10);
        assert_eq!(asked(), ["get /file?per_page=10 http/1.1 again"]);
        assert_eq!(fetch(UpdateChannel::Beta, 50).await.unwrap().len(), 60, "the long list when the short one is not enough");
        assert_eq!(asked().len(), 2);
        let stable = fetch(UpdateChannel::Stable, 1).await.unwrap();
        assert_eq!((stable[0].tag_name.as_str(), stable.len()), ("v1.2.3", 11));
        assert_eq!(asked(), ["get /file?per_page=10 http/1.1 again", "get /file/latest http/1.1"]);
    }

    fn asset(name: &str) -> GhAsset {
        GhAsset {
            name: name.to_string(),
            browser_download_url: format!("https://example.invalid/{name}"),
            digest: None,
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
        let asset = |name: &str| GhAsset { name: name.into(), browser_download_url: String::new(), digest: None };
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
            body: None,
            tag_name: if prerelease { "v0.21.0-nightly.20261006" } else { "v0.21.0" }.into(),
            name: None, target_commitish: "master".into(), draft: false,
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
    fn android_stays_on_beta_until_a_stable_apk_exists() {
        let release = |version: &str, prerelease, name: &str| GhRelease {
            tag_name: format!("Verenu-{version}"),
            name: Some(format!("Verenu {version}")), target_commitish: "a".repeat(40), draft: false,
            prerelease, body: None,
            assets: vec![official_asset(name)],
        };
        let nightly = "Verenu_0.21.0-nightly.20261228_android_arm64-v8a.apk";
        let stable = "Verenu_0.21.0_android_arm64-v8a.apk";
        let mut releases = vec![
            release("0.21.0-nightly.20261228", true, nightly),
            release("0.20.0", false, "Verenu_0.20.0_x64-setup.exe"),
        ];
        let picked = |releases: &[GhRelease], wanted, target| {
            let channel = effective_channel(releases, wanted, target);
            select_compatible_release(releases, channel, target).map(|(_, asset, _)| asset.name.clone())
        };
        assert_eq!(picked(&releases, UpdateChannel::Stable, UpdateTarget::AndroidArm64).as_deref(), Some(nightly));
        assert_eq!(effective_channel(&releases, UpdateChannel::Stable, UpdateTarget::LinuxAppImage), UpdateChannel::Stable);

        releases.insert(0, release("0.21.0", false, stable));
        assert_eq!(picked(&releases, UpdateChannel::Stable, UpdateTarget::AndroidArm64).as_deref(), Some(stable));
        assert_eq!(picked(&releases, UpdateChannel::Beta, UpdateTarget::AndroidArm64).as_deref(), Some(nightly));
        assert!(is_newer("0.21.0", "0.21.0-nightly.20261228"), "a nightly is offered the stable build of its version");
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
        let mut newest = release("Verenu-0.99.0", "master");
        newest.assets = vec![official_asset("Verenu_0.99.0_x64-setup.exe")];
        let mut linux = release("Verenu-0.20.1", "master");
        linux.assets = vec![official_asset("Verenu_0.20.1_amd64.AppImage")];
        let mut unsafe_release = release("Verenu-9.0.0", "master");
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
        let mut latest = release("Verenu-0.20.0", "master");
        latest.assets = vec![official_asset("verenu-0.20.0-2-x86_64.pkg.tar.zst")];
        let mut older_page_entry = release("Verenu-0.20.0", "master");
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

    fn release(tag_name: &str, target_commitish: &str) -> GhRelease {
        release_with_prerelease(
            tag_name,
            target_commitish,
            target_commitish.eq_ignore_ascii_case("dev"),
        )
    }

    fn release_with_prerelease(
        tag_name: &str,
        target_commitish: &str,
        prerelease: bool,
    ) -> GhRelease {
        let assets = release_version(tag_name)
            .map(|version| vec![asset(&format!("Verenu_{version}_x64-setup.exe"))])
            .unwrap_or_default();
        GhRelease {
            body: None,
            tag_name: tag_name.to_string(),
            name: Some(tag_name.to_string()),
            target_commitish: target_commitish.to_string(),
            draft: false,
            prerelease,
            assets,
        }
    }

    fn release_with_name(
        tag_name: &str,
        name: &str,
        target_commitish: &str,
        prerelease: bool,
    ) -> GhRelease {
        let mut release = release_with_prerelease(tag_name, target_commitish, prerelease);
        release.name = Some(name.to_string());
        release
    }

    #[test]
    fn stable_channel_checks_latest_endpoint_when_prereleases_lead_the_page() {
        let nightly = release_with_prerelease("Verenu-0.21.0-nightly.20261005", "master", true);
        let older_stable = release("Verenu-0.20.0", "master");

        assert!(super::needs_latest_stable_fallback(&[
            nightly,
            older_stable
        ]));
        assert!(!super::needs_latest_stable_fallback(&[
            release("Verenu-0.20.0", "master"),
            release_with_prerelease("Verenu-0.21.0-nightly.20261005", "master", true),
        ]));
        assert!(super::needs_latest_stable_fallback(&[]));
    }

    #[test]
    fn release_channels_map_to_the_expected_branches() {
        let releases = [
            release("Verenu-0.15.0", "master"),
            release_with_prerelease("Verenu-0.15.1-beta", "master", true),
            release("Verenu-0.99.0", "feature/testing"),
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
    fn release_channel_picks_the_highest_version_on_that_branch() {
        let releases = [
            release_with_prerelease("Verenu-0.15.1-beta", "master", true),
            release_with_prerelease("Verenu-0.16.0-beta", "master", true),
            release("Verenu-9.0.0", "master"),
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
        let release = release_with_prerelease("Verenu-0.16.2-beta", "master", false);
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
            release_with_prerelease("Verenu-0.99.0-beta", "master", false),
            release_with_prerelease("Verenu-0.16.0", "master", false),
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
            "master",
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
            "master",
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
            release_with_name("Verenu-0.15.0-beta", "Verenu 0.15.0 beta", "master", false);

        assert!(select_release(&[release], UpdateChannel::Stable).is_none());
    }

    #[test]
    fn explicitly_named_beta_releases_are_selected_for_beta_channel() {
        let release = release_with_name("Verenu-0.15.0", "Verenu 0.15.0 beta", "master", false);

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
            "master",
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
        let mut current_release = release("Verenu-0.17.0", "master");
        current_release.assets = vec![asset("Verenu_0.18.0_x64-setup.exe")];
        let other = release("Verenu-0.19.0", "feature/testing");

        assert_eq!(
            select_release(&[current_release, other], UpdateChannel::Stable)
                .expect("stable release")
                .tag_name,
            "Verenu-0.17.0"
        );
    }

    #[test]
    fn commit_sha_targets_use_github_prerelease_metadata_for_channels() {
        let target = "0123456789abcdef0123456789abcdef01234567";
        let releases = [
            release_with_prerelease("Verenu-0.15.0", target, false),
            release_with_prerelease("Verenu-0.15.1-beta", target, true),
        ];

        assert_eq!(
            select_release(&releases, UpdateChannel::Stable)
                .expect("stable SHA-targeted release")
                .tag_name,
            "Verenu-0.15.0"
        );
        assert_eq!(
            select_release(&releases, UpdateChannel::Beta)
                .expect("beta SHA-targeted release")
                .tag_name,
            "Verenu-0.15.1-beta"
        );
    }

    #[test]
    fn draft_releases_are_not_selected() {
        let mut draft = release_with_prerelease("Verenu-9.0.0-beta", "master", true);
        draft.draft = true;
        let releases = [
            draft,
            release_with_prerelease("Verenu-0.15.1-beta", "master", true),
        ];

        assert_eq!(
            select_release(&releases, UpdateChannel::Beta)
                .expect("published beta release")
                .tag_name,
            "Verenu-0.15.1-beta"
        );
    }

    #[test]
    fn malformed_release_tags_are_not_selected() {
        let releases = [
            release("Verenu-013.0", "master"),
            release("Verenu-0.12.1", "master"),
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
            release_with_prerelease("Verenu-0.15.1-beta.2", "master", true),
            release_with_prerelease("Verenu-0.15.1-beta.1", "master", true),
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
