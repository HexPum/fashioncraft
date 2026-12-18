//! Interface language for the menu bar, the view tool rows and their own labels. English is
//! the source text; other languages look it up and fall back to English. The Spanish is in
//! this file and in the modules whose text are their own (grading, home); the Chinese, which
//! needs a font of its own, in [`super::chinese`]; Brazilian Portuguese in
//! [`super::portuguese`], generated from `scripts/pt_br/pt/*.tsv`.
//!
//! Text drawn where a `Language` value is at hand takes it: [`tr`], [`tr_any`], [`status`].
//! Text drawn where none is, as in a window of its own, asks for the language the interface
//! is shown in: [`tr_ui`] for a text, [`trf!`] for one with values.
use super::{chinese, portuguese};
use serde::{Deserialize, Serialize};
use std::cell::Cell;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum Language {
    #[default]
    #[serde(alias = "English")]
    English,
    #[serde(alias = "Spanish", alias = "español", alias = "Español")]
    Spanish,
    #[serde(alias = "Chinese", alias = "中文", alias = "简体中文", alias = "汉语")]
    Chinese,
    #[serde(
        alias = "Portuguese",
        alias = "Português",
        alias = "Portugues",
        alias = "pt",
        alias = "pt-BR",
        alias = "pt_BR"
    )]
    Portuguese,
}

thread_local! {
    /// The language the interface is shown in on this thread; [`Language::show`] sets it.
    static SHOWN: Cell<Language> = const { Cell::new(Language::English) };
}

impl Language {
    pub(super) const ALL: [Self; 4] = [
        Self::English,
        Self::Spanish,
        Self::Chinese,
        Self::Portuguese,
    ];
    /// The language's own name.
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::English => "English",
            Self::Spanish => "Español",
            Self::Chinese => "中文",
            Self::Portuguese => "Português",
        }
    }

    /// The language the interface is shown in on this thread; English until [`Self::show`].
    pub(super) fn current() -> Self {
        SHOWN.with(Cell::get)
    }

    /// Show the interface in this language on this thread from now on.
    pub(super) fn show(self) {
        SHOWN.with(|shown| shown.set(self));
    }

    /// Maps a single POSIX/BCP-47 locale tag to a supported interface language, returning
    /// `None` for unrecognized tags (`fr_FR`, `ja_JP`, Traditional Chinese, etc.) and never
    /// selecting `Chinese` unless `chinese_available` is true.
    ///
    /// Explicit POSIX `C` / `POSIX` locales (including `C.UTF-8`) map to `Some(Self::English)`
    /// so `LC_ALL=C` or `LC_MESSAGES=C` forces English instead of falling through to `LANG` or
    /// OS GUI language lists.
    pub(super) fn from_locale_tag(tag: &str, chinese_available: bool) -> Option<Self> {
        let base = tag.trim().split(['.', '@']).next().unwrap_or("");
        let mut parts = base
            .split(['-', '_'])
            .filter(|part| !part.is_empty())
            .map(str::to_ascii_lowercase);
        let primary = parts.next()?;
        match primary.as_str() {
            "c" | "posix" | "en" => Some(Self::English),
            "es" => Some(Self::Spanish),
            "pt" => Some(Self::Portuguese),
            "zh" => {
                // Stop before BCP-47 singleton extensions (`-u-`, `-t-`, `-x-`).
                let rest: Vec<String> = parts.take_while(|part| part.len() > 1).collect();
                // Map only Simplified Chinese (`zh`, `zh-cn`, `zh-sg`, or `hans` script); reject
                // Traditional Chinese (`hant`, `tw`, `hk`, `mo`) so those locales fall back to
                // the next preferred language or English.
                let simplified = if rest.iter().any(|part| part == "hans") {
                    true
                } else if rest
                    .iter()
                    .any(|part| matches!(part.as_str(), "hant" | "tw" | "hk" | "mo"))
                {
                    false
                } else {
                    rest.is_empty() || rest.iter().any(|part| matches!(part.as_str(), "cn" | "sg"))
                };
                (simplified && chinese_available).then_some(Self::Chinese)
            }
            _ => None,
        }
    }

    /// Picks the first supported language from an ordered sequence of locale tags or
    /// colon-separated `LANGUAGE` lists, defaulting to `English`.
    pub(super) fn from_locale_tags<'a>(
        tags: impl IntoIterator<Item = &'a str>,
        chinese_available: bool,
    ) -> Self {
        for entry in tags {
            for tag in entry.split(':') {
                if let Some(lang) = Self::from_locale_tag(tag, chinese_available) {
                    return lang;
                }
            }
        }
        Self::English
    }

    /// Best-effort startup language inferred from the host OS UI locale, falling back to
    /// `English` when unsupported or when Simplified Chinese lacks its on-disk font.
    pub(super) fn system_default(chinese_available: bool) -> Self {
        let tags = system_locale_tags();
        Self::from_locale_tags(tags.iter().map(String::as_str), chinese_available)
    }
}

#[cfg(any(target_os = "windows", test))]
fn windows_ui_language_tag(ui_lang: u16) -> Option<&'static str> {
    if ui_lang == 0 {
        return None;
    }
    let primary = ui_lang & 0x03ff;
    let sublang = ui_lang >> 10;
    Some(match primary {
        0x09 => "en",
        0x0a => "es",
        // `LANG_CHINESE` (0x04): Simplified neutral (0x00), PRC (0x02), Singapore (0x04);
        // Traditional Taiwan (0x01), Hong Kong (0x03), Macau (0x05), and other sublanguages.
        0x04 => match sublang {
            0x00 | 0x02 | 0x04 => "zh-CN",
            _ => "zh-Hant",
        },
        // Any other non-zero display language is unsupported; emit `"und"` instead of falling
        // through to the regional format locale.
        _ => "und",
    })
}

#[cfg(target_os = "windows")]
fn system_locale_tags() -> Vec<String> {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
        fn GetUserDefaultLocaleName(locale_name: *mut u16, cch_locale_name: i32) -> i32;
    }
    let mut tags = Vec::new();
    // Active Windows display language takes precedence; only query the regional format locale
    // when no UI language ID is reported (`0`).
    let ui_lang = unsafe { GetUserDefaultUILanguage() };
    if let Some(tag) = windows_ui_language_tag(ui_lang) {
        tags.push(tag.to_owned());
        return tags;
    }
    let mut buf = [0u16; 85];
    let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    if len > 1 && (len as usize) <= buf.len() {
        let name = String::from_utf16_lossy(&buf[..(len as usize - 1)]);
        if !name.is_empty() {
            tags.push(name);
        }
    }
    tags
}

#[cfg(any(not(target_os = "windows"), test))]
fn non_empty_env(value: Option<&str>) -> Option<&str> {
    value.map(str::trim).filter(|s| !s.is_empty())
}

#[cfg(any(not(target_os = "windows"), test))]
fn is_posix_c_locale(tag: &str) -> bool {
    let base = tag.trim().split(['.', '@']).next().unwrap_or("");
    base.eq_ignore_ascii_case("c") || base.eq_ignore_ascii_case("posix")
}

#[cfg(any(not(target_os = "windows"), test))]
fn push_language_list(tags: &mut Vec<String>, language: Option<&str>) {
    if let Some(list) = non_empty_env(language) {
        for entry in list.split(':') {
            let entry = entry.trim();
            if !entry.is_empty() {
                tags.push(entry.to_owned());
            }
        }
    }
}

#[cfg(any(not(target_os = "windows"), test))]
fn collect_posix_locale_tags(
    lc_all: Option<&str>,
    language: Option<&str>,
    lc_messages: Option<&str>,
    lang: Option<&str>,
    os_preferred: Vec<String>,
    os_before_lang: bool,
) -> Vec<String> {
    let mut tags = Vec::new();
    if let Some(lc_all) = non_empty_env(lc_all) {
        if is_posix_c_locale(lc_all) {
            tags.push("C".to_owned());
            return tags;
        }
        tags.push(lc_all.to_owned());
        push_language_list(&mut tags, language);
        return tags;
    }
    if let Some(lc_messages) = non_empty_env(lc_messages) {
        if is_posix_c_locale(lc_messages) {
            tags.push("C".to_owned());
            return tags;
        }
        push_language_list(&mut tags, language);
        tags.push(lc_messages.to_owned());
    } else {
        push_language_list(&mut tags, language);
    }
    if os_before_lang {
        tags.extend(os_preferred);
        if let Some(lang) = non_empty_env(lang) {
            tags.push(lang.to_owned());
        }
    } else {
        if let Some(lang) = non_empty_env(lang) {
            tags.push(lang.to_owned());
        }
        tags.extend(os_preferred);
    }
    tags
}

#[cfg(not(target_os = "windows"))]
fn system_locale_tags() -> Vec<String> {
    let lc_all = std::env::var("LC_ALL").ok();
    let language = std::env::var("LANGUAGE").ok();
    let lc_messages = std::env::var("LC_MESSAGES").ok();
    let lang = std::env::var("LANG").ok();
    #[cfg(target_os = "macos")]
    let (os_preferred, os_before_lang) = (macos_preferred_languages(), true);
    #[cfg(not(target_os = "macos"))]
    let (os_preferred, os_before_lang) = (Vec::new(), false);
    collect_posix_locale_tags(
        lc_all.as_deref(),
        language.as_deref(),
        lc_messages.as_deref(),
        lang.as_deref(),
        os_preferred,
        os_before_lang,
    )
}

#[cfg(target_os = "macos")]
fn macos_preferred_languages() -> Vec<String> {
    use std::ffi::{CStr, c_char, c_void};
    const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFLocaleCopyPreferredLanguages() -> *const c_void;
        fn CFArrayGetCount(the_array: *const c_void) -> isize;
        fn CFArrayGetValueAtIndex(the_array: *const c_void, idx: isize) -> *const c_void;
        fn CFStringGetCString(
            the_string: *const c_void,
            buffer: *mut c_char,
            buffer_size: isize,
            encoding: u32,
        ) -> u8;
        fn CFRelease(cf: *const c_void);
    }
    struct CfReleaseGuard(*const c_void);
    impl Drop for CfReleaseGuard {
        fn drop(&mut self) {
            unsafe {
                CFRelease(self.0);
            }
        }
    }
    let mut out = Vec::new();
    unsafe {
        let langs = CFLocaleCopyPreferredLanguages();
        if langs.is_null() {
            return out;
        }
        let _guard = CfReleaseGuard(langs);
        let count = CFArrayGetCount(langs);
        for i in 0..count {
            let cf_str = CFArrayGetValueAtIndex(langs, i);
            if cf_str.is_null() {
                continue;
            }
            let mut buf = [0 as c_char; 128];
            if CFStringGetCString(
                cf_str,
                buf.as_mut_ptr(),
                buf.len() as isize,
                K_CF_STRING_ENCODING_UTF8,
            ) != 0
                && let Ok(s) = CStr::from_ptr(buf.as_ptr()).to_str()
            {
                out.push(s.to_owned());
            }
        }
    }
    out
}

/// Where [`super::settings::apply`] leaves the interface language in the egui context, for
/// widgets drawn without the preferences at hand.
pub(super) const LANGUAGE_KEY: &str = "fashioncraft.language";

/// The interface language as last applied to `ctx`. [`super::settings::apply`] shows the same
/// language on its thread ([`Language::show`]), so [`tr_ui`] and [`trf!`] agree with it.
pub(super) fn ui_language(ctx: &eframe::egui::Context) -> Language {
    ctx.data(|d| d.get_temp::<Language>(eframe::egui::Id::new(LANGUAGE_KEY)))
        .unwrap_or_default()
}

/// `text` in `language`; English text when there is no translation.
pub(super) fn tr(language: Language, text: &'static str) -> &'static str {
    translated(language, text).unwrap_or(text)
}

/// `text` in the language's own table; none in English, or for text it has no name for.
fn translated(language: Language, text: &str) -> Option<&'static str> {
    match language {
        Language::English => None,
        Language::Spanish => spanish(text),
        Language::Chinese => chinese::chinese(text),
        Language::Portuguese => portuguese::portuguese(text),
    }
}

/// A new copy's name in `language`, for the names the garment core gives copies ("X copy")
/// and mirrored copies ("X mirror"); none in English or for other names.
pub(super) fn copy_name(language: Language, name: &str) -> Option<String> {
    if language == Language::English {
        return None;
    }
    [(" mirror", "(mirror)"), (" copy", "(copy)")]
        .into_iter()
        .find_map(|(suffix, mark)| {
            name.strip_suffix(suffix)
                .map(|base| format!("{base} {}", tr(language, mark)))
        })
}

/// Normalize a default English piece name into its canonical lowercase space-separated key,
/// matching only standard built-in pattern piece names so custom names stay verbatim.
fn standard_piece_key(raw: &str) -> Option<&'static str> {
    let mut norm = String::with_capacity(raw.len());
    let mut prev_space = false;
    for ch in raw.trim().chars() {
        if matches!(ch, '-' | '_' | ' ') {
            if !prev_space && !norm.is_empty() {
                norm.push(' ');
                prev_space = true;
            }
        } else if ch.is_ascii() {
            norm.push(ch.to_ascii_lowercase());
            prev_space = false;
        } else {
            return None;
        }
    }
    Some(match norm.as_str() {
        "front" => "front",
        "back" => "back",
        "front left" | "left front" => "front left",
        "front right" | "right front" => "front right",
        "back left" | "left back" => "back left",
        "back right" | "right back" => "back right",
        "bodice front left" | "front bodice left" => "bodice front left",
        "bodice front right" | "front bodice right" => "bodice front right",
        "bodice front" | "front bodice" => "bodice front",
        "bodice back" | "back bodice" => "bodice back",
        "bodice" => "bodice",
        "side front left" => "side front left",
        "side front right" => "side front right",
        "side back left" => "side back left",
        "side back right" => "side back right",
        "lapel" => "lapel",
        "lapel left" | "left lapel" => "lapel left",
        "lapel right" | "right lapel" => "lapel right",
        "collar" => "collar",
        "upper collar" | "collar upper" => "upper collar",
        "under collar" | "collar under" => "under collar",
        "collar stand" => "collar stand",
        "collar fall" => "collar fall",
        "sleeve" => "sleeve",
        "sleeve left" | "left sleeve" => "sleeve left",
        "sleeve right" | "right sleeve" => "sleeve right",
        "sleeve upper left" | "upper sleeve left" => "sleeve upper left",
        "sleeve upper right" | "upper sleeve right" => "sleeve upper right",
        "sleeve under left" | "under sleeve left" => "sleeve under left",
        "sleeve under right" | "under sleeve right" => "sleeve under right",
        "cuff" => "cuff",
        "cuff left" | "left cuff" => "cuff left",
        "cuff right" | "right cuff" => "cuff right",
        "belt" => "belt",
        "belt left" | "left belt" => "belt left",
        "belt right" | "right belt" => "belt right",
        "welt" => "welt",
        "welt left" | "left welt" => "welt left",
        "welt right" | "right welt" => "welt right",
        "pocket" => "pocket",
        "pocket left" | "left pocket" => "pocket left",
        "pocket right" | "right pocket" => "pocket right",
        "pocket flap" => "pocket flap",
        "pocket bag" => "pocket bag",
        "hood" => "hood",
        "hood left" | "left hood" => "hood left",
        "hood right" | "right hood" => "hood right",
        "waistband" => "waistband",
        "yoke" => "yoke",
        "placket" => "placket",
        "facing" => "facing",
        "lining" => "lining",
        "skirt front" => "skirt front",
        "skirt back" => "skirt back",
        "trouser front" => "trouser front",
        "trouser back" => "trouser back",
        "panel" => "panel",
        "piece" => "piece",
        _ => return None,
    })
}

fn match_case(source: &str, translated: &str) -> String {
    let trimmed = source.trim();
    let has_alpha = trimmed.chars().any(|c| c.is_ascii_alphabetic());
    if has_alpha
        && trimmed
            .chars()
            .filter(|c| c.is_ascii_alphabetic())
            .all(|c| c.is_ascii_uppercase())
    {
        return translated.to_uppercase();
    }
    if trimmed
        .chars()
        .next()
        .is_some_and(|c| c.is_ascii_uppercase())
    {
        let mut chars = translated.chars();
        if let Some(first) = chars.next() {
            return format!("{}{}", first.to_uppercase(), chars.as_str());
        }
    }
    translated.to_owned()
}

/// Display name for a pattern piece in `language`: translates standard default English piece
/// names (including numeric suffixes like `"front 2"` and copy/mirror labels) while leaving
/// custom renamed names verbatim.
pub(super) fn piece_display_name(language: Language, name: &str) -> String {
    if language == Language::English {
        return name.to_owned();
    }
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return name.to_owned();
    }
    if let Some(rest) = trimmed
        .strip_prefix("Copy of ")
        .or_else(|| trimmed.strip_prefix("copy of "))
    {
        let inner = piece_display_name(language, rest);
        return tr(language, "Copy of {}").replace("{}", &inner);
    }
    for (suffix, mark) in [
        (" mirror", "(mirror)"),
        (" copy", "(copy)"),
        (" (mirror)", "(mirror)"),
        (" (copy)", "(copy)"),
    ] {
        if let Some(base) = trimmed.strip_suffix(suffix) {
            let localized_base = piece_display_name(language, base);
            return format!("{localized_base} {}", tr(language, mark));
        }
    }
    if let Some(key) = standard_piece_key(trimmed) {
        return match_case(trimmed, tr(language, key));
    }
    if let Some(split) = trimmed.rfind([' ', '_', '-']) {
        let (base, num) = (&trimmed[..split], &trimmed[split + 1..]);
        if !num.is_empty()
            && num.chars().all(|c| c.is_ascii_digit())
            && let Some(key) = standard_piece_key(base)
        {
            return format!("{} {num}", match_case(base, tr(language, key)));
        }
    }
    name.to_owned()
}

fn standard_seam_key(raw: &str) -> Option<&'static str> {
    let mut norm = String::with_capacity(raw.len());
    let mut prev_sep = false;
    for ch in raw.trim().chars() {
        if matches!(ch, ' ' | '-' | '_') {
            if !prev_sep && !norm.is_empty() {
                norm.push('-');
                prev_sep = true;
            }
        } else if ch.is_ascii() {
            norm.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else {
            return None;
        }
    }
    while norm.ends_with('-') {
        norm.pop();
    }
    Some(match norm.as_str() {
        "shoulder-right" => "shoulder-right",
        "shoulder-left" => "shoulder-left",
        "side-right" => "side-right",
        "side-left" => "side-left",
        "sleeve-right" => "sleeve-right",
        "sleeve-left" => "sleeve-left",
        "sleeve-right-front" => "sleeve-right-front",
        "sleeve-left-front" => "sleeve-left-front",
        "sleeve-right-back" => "sleeve-right-back",
        "sleeve-left-back" => "sleeve-left-back",
        "sleeve-right-underarm" => "sleeve-right-underarm",
        "sleeve-left-underarm" => "sleeve-left-underarm",
        "cuff-right" => "cuff-right",
        "cuff-left" => "cuff-left",
        "cuff-right-attach" => "cuff-right-attach",
        "cuff-left-attach" => "cuff-left-attach",
        "cuff-right-closing" => "cuff-right-closing",
        "cuff-left-closing" => "cuff-left-closing",
        "collar-attach" => "collar-attach",
        "collar-stand-attach" => "collar-stand-attach",
        "collar-upper-attach" => "collar-upper-attach",
        "collar-roll" => "collar-roll",
        "collar-closing" => "collar-closing",
        "lapel-right-roll" | "lapel-roll-right" => "lapel-right-roll",
        "lapel-left-roll" | "lapel-roll-left" => "lapel-left-roll",
        "belt-closing" => "belt-closing",
        "belt-side-right" => "belt-side-right",
        "belt-side-left" => "belt-side-left",
        "welt-right" => "welt-right",
        "welt-left" => "welt-left",
        "welt-right-stitch" => "welt-right-stitch",
        "welt-left-stitch" => "welt-left-stitch",
        "pocket-right-stitch" => "pocket-right-stitch",
        "pocket-left-stitch" => "pocket-left-stitch",
        "pocket-stitch" => "pocket-stitch",
        "pocket-attach" => "pocket-attach",
        "hood-attach" => "hood-attach",
        "hood-crown" => "hood-crown",
        "hood-right" => "hood-right",
        "hood-left" => "hood-left",
        "hood-seam" => "hood-seam",
        "placket-base" => "placket-base",
        "placket-over-attach" => "placket-over-attach",
        "placket-under-attach" => "placket-under-attach",
        "front-center" => "front-center",
        "back-center" => "back-center",
        "centre-seam" | "center-seam" => "centre-seam",
        "hem-band" => "hem-band",
        "hem-band-attach" => "hem-band-attach",
        "hem-band-closing" => "hem-band-closing",
        "raglan-front-right" => "raglan-front-right",
        "raglan-front-left" => "raglan-front-left",
        "raglan-back-right" => "raglan-back-right",
        "raglan-back-left" => "raglan-back-left",
        "waist" => "waist",
        "waist-front" => "waist-front",
        "waist-back" => "waist-back",
        "waist-right" => "waist-right",
        "waist-left" => "waist-left",
        "waistband-attach" => "waistband-attach",
        "waistband-closing" => "waistband-closing",
        "waistband-front" => "waistband-front",
        "waistband-back" => "waistband-back",
        "waistband-right" => "waistband-right",
        "waistband-left" => "waistband-left",
        "crotch" => "crotch",
        "inseam-right" => "inseam-right",
        "inseam-left" => "inseam-left",
        "outseam-right" => "outseam-right",
        "outseam-left" => "outseam-left",
        "bust-dart-right" => "bust-dart-right",
        "bust-dart-left" => "bust-dart-left",
        "auto-seam" => "auto-seam",
        "seam" => "Seam",
        _ => return None,
    })
}

/// Display name for a seam identifier in `language`: translates standard garment-template
/// seam IDs (including optional numeric suffixes like `"seam-1"` or `"shoulder-right-2"`)
/// while preserving custom user-named seam IDs verbatim.
pub(super) fn seam_display_name(language: Language, id: &str) -> String {
    if language == Language::English {
        return id.to_owned();
    }
    let trimmed = id.trim();
    if trimmed.is_empty() {
        return id.to_owned();
    }
    if let Some(key) = standard_seam_key(trimmed) {
        return match_case("Seam", tr(language, key));
    }
    if let Some(split) = trimmed.rfind(['-', '_', ' ']) {
        let (base, num) = (&trimmed[..split], &trimmed[split + 1..]);
        if !num.is_empty()
            && num.chars().all(|c| c.is_ascii_digit())
            && let Some(key) = standard_seam_key(base)
        {
            return format!("{} {num}", match_case("Seam", tr(language, key)));
        }
    }
    id.to_owned()
}

fn normalize_ascii_id(raw: &str) -> Option<String> {
    let mut norm = String::with_capacity(raw.len());
    let mut prev_sep = false;
    for ch in raw.trim().chars() {
        if matches!(ch, ' ' | '-' | '_') {
            if !prev_sep && !norm.is_empty() {
                norm.push('-');
                prev_sep = true;
            }
        } else if ch.is_ascii() {
            norm.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else {
            return None;
        }
    }
    while norm.ends_with('-') {
        norm.pop();
    }
    (!norm.is_empty()).then_some(norm)
}

fn standard_boundary_key(norm: &str) -> Option<&'static str> {
    Some(match norm {
        "top" => "boundary:top",
        "bottom" => "boundary:bottom",
        "left" => "boundary:left",
        "right" => "boundary:right",
        "hem" => "boundary:hem",
        "hem-right" => "boundary:hem-right",
        "hem-left" => "boundary:hem-left",
        "armhole" => "boundary:armhole",
        "armhole-right" => "boundary:armhole-right",
        "armhole-left" => "boundary:armhole-left",
        "neck" => "boundary:neck",
        "neck-front" => "boundary:neck-front",
        "neck-back" => "boundary:neck-back",
        "neck-right" => "boundary:neck-right",
        "neck-left" => "boundary:neck-left",
        "neck-mid-right" => "boundary:neck-mid-right",
        "neck-mid-left" => "boundary:neck-mid-left",
        "neck-end-right" => "boundary:neck-end-right",
        "neck-end-left" => "boundary:neck-end-left",
        "neck-bottom" => "boundary:neck-bottom",
        "neck-seam" => "boundary:neck-seam",
        "neckline" => "boundary:neckline",
        "cap" => "boundary:cap",
        "underarm" => "boundary:underarm",
        "underarm-front" => "boundary:underarm-front",
        "underarm-back" => "boundary:underarm-back",
        "cuff" => "boundary:cuff",
        "shoulder" => "boundary:shoulder",
        "side" => "boundary:side",
        "inseam" => "boundary:inseam",
        "outseam" => "boundary:outseam",
        "outseam-upper" => "boundary:outseam-upper",
        "outseam-lower" => "boundary:outseam-lower",
        "front" => "boundary:front",
        "back" => "boundary:back",
        "front-right" => "boundary:front-right",
        "front-left" => "boundary:front-left",
        "back-right" => "boundary:back-right",
        "back-left" => "boundary:back-left",
        "front-edge" => "boundary:front-edge",
        "front-edge-right" => "boundary:front-edge-right",
        "front-edge-left" => "boundary:front-edge-left",
        "back-edge" => "boundary:back-edge",
        "gorge-right" => "boundary:gorge-right",
        "gorge-left" => "boundary:gorge-left",
        "lapel-gorge-right" => "boundary:lapel-gorge-right",
        "lapel-gorge-left" => "boundary:lapel-gorge-left",
        "lapel-edge-right" => "boundary:lapel-edge-right",
        "lapel-edge-left" => "boundary:lapel-edge-left",
        "lapel-notch-right" => "boundary:lapel-notch-right",
        "lapel-notch-left" => "boundary:lapel-notch-left",
        "lapel-top-right" => "boundary:lapel-top-right",
        "lapel-top-left" => "boundary:lapel-top-left",
        "roll" => "boundary:roll",
        "roll-line" => "boundary:roll-line",
        "roll-right" => "boundary:roll-right",
        "roll-left" => "boundary:roll-left",
        "attach" => "boundary:attach",
        "attach-right" => "boundary:attach-right",
        "attach-left" => "boundary:attach-left",
        "attach-back" => "boundary:attach-back",
        "free" => "boundary:free",
        "free-right" => "boundary:free-right",
        "free-left" => "boundary:free-left",
        "free-back-right" => "boundary:free-back-right",
        "free-back-left" => "boundary:free-back-left",
        "base" => "boundary:base",
        "base-right" => "boundary:base-right",
        "base-left" => "boundary:base-left",
        "centre" | "center" => "boundary:centre",
        "centre-front" | "center-front" => "boundary:centre-front",
        "centre-back" | "center-back" => "boundary:centre-back",
        "outer" => "boundary:outer",
        "inner" => "boundary:inner",
        "crown" => "boundary:crown",
        "leg" => "boundary:leg",
        "leg-right" => "boundary:leg-right",
        "leg-left" => "boundary:leg-left",
        "hip" => "boundary:hip",
        "hip-right" => "boundary:hip-right",
        "hip-left" => "boundary:hip-left",
        "waist-front-right" => "boundary:waist-front-right",
        "waist-front-left" => "boundary:waist-front-left",
        "waist-back-right" => "boundary:waist-back-right",
        "waist-back-left" => "boundary:waist-back-left",
        "raglan-front" => "boundary:raglan-front",
        "raglan-back" => "boundary:raglan-back",
        "raglan-right" => "boundary:raglan-right",
        "raglan-left" => "boundary:raglan-left",
        "slit-right" => "boundary:slit-right",
        "slit-left" => "boundary:slit-left",
        "slit-base" => "boundary:slit-base",
        "strap-right" => "boundary:strap-right",
        "strap-left" => "boundary:strap-left",
        "strap-inner" => "boundary:strap-inner",
        "strap-outer" => "boundary:strap-outer",
        "strap-root" => "boundary:strap-root",
        "strap-root-right" => "boundary:strap-root-right",
        "strap-root-left" => "boundary:strap-root-left",
        "gusset" => "boundary:gusset",
        "gusset-front" => "boundary:gusset-front",
        "gusset-side" => "boundary:gusset-side",
        "pouch" => "boundary:pouch",
        "pouch-right" => "boundary:pouch-right",
        "pouch-left" => "boundary:pouch-left",
        "cup-right" => "boundary:cup-right",
        "cup-left" => "boundary:cup-left",
        "placket-over" => "boundary:placket-over",
        "placket-under" => "boundary:placket-under",
        "end-a" => "boundary:end-a",
        "end-b" => "boundary:end-b",
        "end-front" => "boundary:end-front",
        "end-back" => "boundary:end-back",
        "end-centre" | "end-center" => "boundary:end-centre",
        "end-side" => "boundary:end-side",
        "end-plus" => "boundary:end-plus",
        "end-minus" => "boundary:end-minus",
        "plus" => "boundary:plus",
        "minus" => "boundary:minus",
        "top-right" => "boundary:top-right",
        "top-left" => "boundary:top-left",
        "bottom-right" => "boundary:bottom-right",
        "bottom-left" => "boundary:bottom-left",
        "top-side-right" => "boundary:top-side-right",
        "top-side-left" => "boundary:top-side-left",
        "style" => "boundary:style",
        "fold" => "boundary:fold",
        "cut" => "boundary:cut",
        "dart" => "boundary:dart",
        "pocket" => "boundary:pocket",
        "button-bar" => "boundary:button-bar",
        _ => return None,
    })
}

fn boundary_base_key(norm: &str) -> Option<&'static str> {
    standard_boundary_key(norm)
        .or_else(|| standard_seam_key(norm).filter(|&k| k != "Seam" && k != "auto-seam"))
}

/// Display name for a pattern boundary or internal line identifier in `language`: translates
/// standard garment-template boundary IDs (including structural seam edges, directional suffixes,
/// and numeric suffixes like `"side-right-2"` or `"attach-back-l1"`) while preserving custom
/// user-named boundaries verbatim.
pub(super) fn boundary_display_name(language: Language, name: &str) -> String {
    if language == Language::English {
        return name.to_owned();
    }
    let trimmed = name.trim();
    if trimmed.is_empty() {
        return name.to_owned();
    }
    let Some(norm) = normalize_ascii_id(trimmed) else {
        return name.to_owned();
    };
    if let Some(key) = boundary_base_key(&norm) {
        return match_case(trimmed, tr(language, key));
    }
    if let Some((base, suf)) = norm.rsplit_once('-') {
        if !suf.is_empty() && suf.chars().all(|c| c.is_ascii_digit()) {
            if let Some(key) = boundary_base_key(base) {
                return format!("{} {suf}", match_case(trimmed, tr(language, key)));
            }
        } else if (suf == "a" || suf == "b")
            && let Some(key) = boundary_base_key(base)
        {
            return format!(
                "{} {}",
                match_case(trimmed, tr(language, key)),
                suf.to_ascii_uppercase()
            );
        } else if let Some((side_ch, digits)) = suf
            .as_bytes()
            .first()
            .copied()
            .zip(suf.get(1..))
            .filter(|(c, d)| {
                (*c == b'l' || *c == b'r') && !d.is_empty() && d.chars().all(|x| x.is_ascii_digit())
            })
            && let Some(key) = boundary_base_key(base)
        {
            let side_tag = match (language, side_ch) {
                (Language::Spanish, b'l') => "izq.",
                (Language::Spanish, b'r') => "der.",
                (Language::Chinese, b'l') => "左",
                (Language::Chinese, b'r') => "右",
                (Language::Portuguese, b'l') => "esq.",
                (Language::Portuguese, b'r') => "dir.",
                _ => "",
            };
            return format!(
                "{} {side_tag} {digits}",
                match_case(trimmed, tr(language, key))
            );
        }
    }
    name.to_owned()
}

/// Concise, localized display label for a fabric name, keeping underlying `Fabric.name` intact.
///
/// - `"{preset} (approx.)"` localizes the preset name and suffix (`" (aprox.)"` in ES, `"（约）"` in ZH).
/// - Isolated piece clones `"{preset} (approx.) ({piece})"` or `"{preset} ({piece})"` put the
///   localized piece name first as `"{piece_localized} · {preset_localized}"` so truncated labels
///   always show which piece owns the fabric.
pub(super) fn fabric_display_name(language: Language, name: &str) -> String {
    let trimmed = name.trim();
    if let Some(without_close) = trimmed.strip_suffix(')')
        && let Some((base, inner)) = without_close.rsplit_once(" (")
        && !base.is_empty()
        && !inner.is_empty()
    {
        if inner == "approx." {
            let preset = tr_any(language, base);
            return match language {
                Language::English => format!("{preset} (approx.)"),
                Language::Spanish => format!("{preset} (aprox.)"),
                Language::Chinese => format!("{preset}（约）"),
                Language::Portuguese => format!("{preset} (aprox.)"),
            };
        }
        let preset = fabric_display_name(language, base);
        let piece = piece_display_name(language, inner);
        return format!("{piece} · {preset}");
    }
    if let Some(base) = trimmed.strip_suffix(" copy") {
        let localized_base = fabric_display_name(language, base);
        return if language == Language::English {
            trimmed.to_owned()
        } else {
            format!("{localized_base} {}", tr(language, "(copy)"))
        };
    }
    tr_any(language, trimmed).to_owned()
}

/// `text` in `language` for text known only at run time, such as an edit's name; English
/// text when there is no translation.
pub(super) fn tr_any(language: Language, text: &str) -> &str {
    translated(language, text).unwrap_or(text)
}

/// Status messages that carry data, as templates: each `{}` stands for a value, kept as it
/// is in the translation, in the same order.
const STATUS_TEMPLATES: &[(&str, &str)] = &[
    (
        "{} laid over the pieces they are sewn to",
        "Superposición encima de sus piezas cosidas: {}",
    ),
    (
        "{} laid under the pieces they are sewn to",
        "Superposición debajo de sus piezas cosidas: {}",
    ),
    (
        "not brought along a seam, no sewn points: {}",
        "sin acercar a su costura, sin puntos cosidos: {}",
    ),
    (
        "not brought along a seam, turned away from it: {}",
        "sin acercar a su costura, girada en sentido contrario: {}",
    ),
    (
        "not brought along a seam, it would open a sewn part: {}",
        "sin acercar a su costura, abriría una parte ya cosida: {}",
    ),
    (
        "Piece traced on the body ({} % stretch on average) · simulate to settle",
        "Pieza trazada sobre el cuerpo ({} % de estiramiento medio) · simula para asentarla",
    ),
    (
        "Piece made, but it cannot start on the body ({}); it starts in front",
        "Pieza creada, pero no puede empezar sobre el cuerpo ({}); empieza delante",
    ),
    (
        "Patterns at 1:1 saved: 1 pages in {}",
        "Patrones a 1:1 guardados: 1 página en {}",
    ),
    (
        "Patterns at 1:1 saved: {} pages in {}",
        "Patrones a 1:1 guardados: {} páginas en {}",
    ),
    (
        "Alembic saved: {} frames in {}",
        "Alembic guardado: {} fotogramas en {}",
    ),
    (
        "Avatar made to {} / {} / {} / {} / {} / {} cm · confirm to replace the current one",
        "Avatar hecho a {} / {} / {} / {} / {} / {} cm · confirma para sustituir el actual",
    ),
    ("Source: {}", "Origen: {}"),
    (
        "Recorded {} frames · scrub the timeline to play the take back",
        "Grabados {} fotogramas · recorre la línea de tiempo para reproducir la toma",
    ),
    (
        "Recording stopped after {} frames",
        "Grabación detenida tras {} fotogramas",
    ),
    ("Recording… {} %", "Grabando… {} %"),
    ("{} vertices · {} triangles", "{} vértices · {} triángulos"),
    ("Size X/Y/Z: {} / {} / {} m", "Tamaño X/Y/Z: {} / {} / {} m"),
    (
        "Min: {}, {}, {} m · Max: {}, {}, {} m",
        "Mín.: {}, {}, {} m · Máx.: {}, {}, {} m",
    ),
    (
        "Graphic {} lies across the cut; move it first",
        "El gráfico {} queda sobre el corte; muévelo antes",
    ),
    (
        "Trim {} lies across the cut; move it first",
        "El avío {} queda sobre el corte; muévelo antes",
    ),
    (
        "Tack {} lies across the cut; move it first",
        "El hilván {} queda sobre el corte; muévelo antes",
    ),
    (
        "Graphic {} lies outside the new outline; move it first",
        "El gráfico {} queda fuera del contorno nuevo; muévelo antes",
    ),
    (
        "Trim {} lies outside the new outline; move it first",
        "El avío {} queda fuera del contorno nuevo; muévelo antes",
    ),
    (
        "Tack {} lies outside the new outline; move it first",
        "El hilván {} queda fuera del contorno nuevo; muévelo antes",
    ),
    (
        "Internal line {} lies outside the new outline; delete it first",
        "La línea interna {} queda fuera del contorno nuevo; bórrala antes",
    ),
    (
        "Capturing the take… frame {} of {}",
        "Capturando la toma… fotograma {} de {}",
    ),
    (
        "Copied {} panels and {} internal seams · Ctrl+V to paste",
        "Copiadas {} piezas y {} costuras internas · Ctrl+V para pegar",
    ),
    (
        "Exported {}: {} vertices, {} faces, {} textures",
        "Exportado {}: {} vértices, {} caras, {} texturas",
    ),
    (
        "Exported {} rigged, with the take as an animation",
        "Exportado {} con esqueleto y la toma como animación",
    ),
    (
        "Exported {} rigged to the avatar skeleton",
        "Exportado {} con el esqueleto del avatar",
    ),
    (
        "Exported {} with the take as an animation",
        "Exportado {} con la toma como animación",
    ),
    ("Exported {}", "Exportado {}"),
    ("Guide at {}", "Guía en {}"),
    ("Guide moved to {}", "Guía movida a {}"),
    (
        "Internal line → {} · now click inside this panel",
        "Línea interna → {} · ahora haz clic dentro de esta pieza",
    ),
    ("Key set at {} s", "Clave puesta en {} s"),
    (
        "MDD cache saved: {} frames in {}",
        "Caché MDD guardada: {} fotogramas en {}",
    ),
    ("Motion: {}", "Movimiento: {}"),
    (
        "Moving into the pose over {} steps…",
        "Pasando a la pose en {} pasos…",
    ),
    ("Moving into the pose… {} %", "Pasando a la pose… {} %"),
    (
        "Not superimposed: the pieces would start intersecting ({})",
        "No se superpone: las piezas empezarían cruzándose ({})",
    ),
    (
        "OBJ sequence saved: {} frames of the cloth and the avatar in {}",
        "Secuencia OBJ guardada: {} fotogramas de la tela y el avatar en {}",
    ),
    (
        "Open failed; current document retained: {}",
        "No se pudo abrir; se conserva el documento actual: {}",
    ),
    (
        "Point cache saved: {} frames in {}",
        "Caché de puntos guardada: {} fotogramas en {}",
    ),
    (
        "Preferences could not be saved: {}",
        "No se pudieron guardar las preferencias: {}",
    ),
    ("Reaching with the {}", "Alcanzando con {}"),
    (
        "Recovery save failed: {}",
        "Falló la copia de recuperación: {}",
    ),
    ("Report failed: {}", "Falló el informe: {}"),
    (
        "Report saved · path copied · {}",
        "Informe guardado · ruta copiada · {}",
    ),
    ("Save failed: {}", "No se pudo guardar: {}"),
    (
        "Selection inverted: {} selected",
        "Selección invertida: {} seleccionadas",
    ),
    (
        "View “{}” saved with the project",
        "Vista «{}» guardada con el proyecto",
    ),
    ("View “{}” updated", "Vista «{}» actualizada"),
    ("View “{}” deleted", "Vista «{}» borrada"),
    (
        "{} back on the arrangement · the rest keeps its drape",
        "{} de vuelta en la colocación · el resto conserva su drapeado",
    ),
    (
        "{} panels selected · drag to arrange in 2D · Ctrl+C to copy",
        "{} piezas seleccionadas · arrastra para colocarlas en 2D · Ctrl+C para copiar",
    ),
    (
        "{} panels selected · {} · {} · moved pieces keep their drape",
        "{} piezas seleccionadas · {} · {} · las piezas movidas conservan su drapeado",
    ),
    (
        "{}: select a piece, then click the point to place it",
        "{}: selecciona una pieza y haz clic en el punto para colocarla",
    ),
    (
        "Motion imported: {} keys over {} s from {}",
        "Movimiento importado: {} claves en {} s de {}",
    ),
    (
        "{} added · the points stay where they are",
        "{} añadidos · los puntos se quedan donde están",
    ),
    ("AI agent ({}): {}", "Agente de IA ({}): {}"),
    (
        "AI agents could not start: {}",
        "No se pudieron iniciar los agentes de IA: {}",
    ),
    (
        "OGC initial intersection between faces {} and {}; reset/rearrange before simulating",
        "Intersección inicial OGC entre las caras {} y {}; restablece o recoloca antes de simular",
    ),
    (
        "OGC degenerate face on {} at ({}, {}) cm; step rejected — undo or reset the arrangement",
        "Cara degenerada OGC en {} en ({}, {}) cm; paso rechazado — deshaz o restablece la colocación",
    ),
    (
        "Non-finite GPU VBD local energy, gradient, or Hessian; state unchanged (vertex {})",
        "Energía local, gradiente o matriz hessiana GPU VBD no finitos; el estado no ha cambiado (vértice {})",
    ),
    (
        "GPU VBD hit singular contact/bending sentinel; state unchanged (vertex {})",
        "GPU VBD alcanzó un valor centinela singular de contacto o flexión; el estado no ha cambiado (vértice {})",
    ),
    (
        "All {} seams match within 1 mm",
        "Las {} costuras coinciden dentro de 1 mm",
    ),
    (
        "{} of {} seams could not be measured · see the audit",
        "{} de {} costuras no pudieron medirse · consulta la revisión",
    ),
    (
        "{} of {} seams differ by more than 1 mm: {}",
        "{} de {} costuras difieren en más de 1 mm: {}",
    ),
    (
        "Line prolonged to {}, with a new point there",
        "Línea prolongada hasta {}, con un punto nuevo allí",
    ),
    (
        "{} stored seams of archived pieces were removed",
        "se eliminaron {} costuras guardadas de piezas archivadas",
    ),
];

/// The values `text` puts where `template` has `{}`, when it fits the template.
fn fill_in<'a>(template: &str, text: &'a str) -> Option<Vec<&'a str>> {
    let parts: Vec<&str> = template.split("{}").collect();
    let mut rest = text.strip_prefix(parts[0])?;
    let mut values = Vec::with_capacity(parts.len() - 1);
    for (k, part) in parts.iter().enumerate().skip(1) {
        let at = if k + 1 == parts.len() {
            // The last literal closes the text.
            if !rest.ends_with(part) {
                return None;
            }
            rest.len() - part.len()
        } else {
            rest.find(part)?
        };
        if part.is_empty() && k + 1 < parts.len() {
            return None;
        }
        values.push(&rest[..at]);
        rest = &rest[at + part.len()..];
    }
    (rest.is_empty() && values.iter().all(|v| !v.is_empty())).then_some(values)
}

fn is_archived_seam_notice(text: &str) -> bool {
    text == "1 stored seam of archived pieces was removed"
        || text
            .strip_suffix(" stored seams of archived pieces were removed")
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn status_direct(language: Language, text: &str) -> Option<String> {
    if let Some(t) = translated(language, text) {
        return Some(t.to_owned());
    }
    if language == Language::Chinese {
        let mut templates: Vec<&(&str, &str)> = chinese::TEMPLATES
            .iter()
            .chain(chinese::STATUS_TEMPLATES)
            .collect();
        templates.sort_by_key(|(template, _)| std::cmp::Reverse(own_words(template)));
        for (template, translation) in templates {
            if *template == "{} stored seams of archived pieces were removed"
                && text.contains(" · ")
            {
                continue;
            }
            if let Some(out) = weave(template, translation, text, &chinese::template_value) {
                return Some(out);
            }
        }
        return None;
    }
    if language == Language::Portuguese {
        let mut templates: Vec<&(&str, &str)> = portuguese::TEMPLATES
            .iter()
            .chain(portuguese::STATUS_TEMPLATES)
            .collect();
        templates.sort_by_key(|(template, _)| std::cmp::Reverse(own_words(template)));
        for (template, translation) in templates {
            if *template == "{} stored seams of archived pieces were removed"
                && text.contains(" · ")
            {
                continue;
            }
            if let Some(out) = weave(template, translation, text, &portuguese::template_value) {
                return Some(out);
            }
        }
        return None;
    }
    for (template, translation) in STATUS_TEMPLATES {
        if *template == "{} stored seams of archived pieces were removed" && text.contains(" · ") {
            continue;
        }
        let spanish_boundary = |v: &str| boundary_display_name(Language::Spanish, v);
        let value_fn: &dyn Fn(&str) -> String = if *template == "AI agent ({}): {}" {
            &spanish_agent_value
        } else if *template == "Line prolonged to {}, with a new point there" {
            &spanish_boundary
        } else {
            &counted_nouns
        };
        if let Some(out) = weave(template, translation, text, value_fn) {
            return Some(out);
        }
    }
    None
}

/// A status message in `language`: its translation when there is one, a translated
/// template filled with the message's own values when it fits one, else as it is.
pub(super) fn status(language: Language, text: &str) -> std::borrow::Cow<'_, str> {
    if language == Language::English {
        return text.into();
    }
    if let Some((prefix, suffix)) = text.rsplit_once(" · ")
        && is_archived_seam_notice(suffix)
        && let Some(tx_suffix) = status_direct(language, suffix)
    {
        return format!("{} · {tx_suffix}", status(language, prefix)).into();
    }
    if let Some(out) = status_direct(language, text) {
        return out.into();
    }
    if let Some(no_paren) = text.strip_suffix(')')
        && let Some((prefix, pieces)) = no_paren.rsplit_once(" (")
        && let Some(tx_prefix) = status_direct(language, prefix)
    {
        let tx_pieces: Vec<String> = pieces
            .split(',')
            .map(|p| piece_display_name(language, p.trim()))
            .collect();
        return format!("{tx_prefix} ({})", tx_pieces.join(", ")).into();
    }
    if let Some((prefix, suffix)) = text.rsplit_once(" · ")
        && let Some(tx_suffix) = status_direct(language, suffix)
    {
        return format!("{} · {tx_suffix}", status(language, prefix)).into();
    }
    text.into()
}

/// Translates known AI agent sources (`Assistant`) and tool names (`screenshot`, `simulate`, …)
/// in Spanish status lines while leaving identifiers like `MCP` untouched.
fn spanish_agent_value(value: &str) -> String {
    spanish(value).map_or_else(|| counted_nouns(value), str::to_owned)
}

/// A counted value such as "3 pieces" or "1 pin" with its noun in Spanish.
fn counted_nouns(value: &str) -> String {
    const NOUNS: [(&str, &str); 8] = [
        ("pieces", "piezas"),
        ("piece", "pieza"),
        ("pins", "alfileres"),
        ("pin", "alfiler"),
        ("panels", "piezas"),
        ("panel", "pieza"),
        ("frames", "fotogramas"),
        ("frame", "fotograma"),
    ];
    match value.split_once(' ') {
        Some((number, noun)) if number.chars().all(|c| c.is_ascii_digit()) => NOUNS
            .iter()
            .find(|(en, _)| *en == noun)
            .map_or_else(|| value.to_string(), |(_, es)| format!("{number} {es}")),
        _ => value.to_string(),
    }
}

/// `text` in the language the interface is shown in ([`Language::current`]), for text drawn
/// where no `Language` value is at hand; English text when there is no translation.
pub(super) fn tr_ui(text: &str) -> &str {
    translated(Language::current(), text).unwrap_or(text)
}

/// A message with values in the language the interface is shown in: `text` as the English
/// `template` reads with its values in, said again from `template`'s translation with the same
/// values, a counted one in Chinese ("3 pieces"); `text` itself when the language has no
/// translation of `template`. [`trf!`] is the way to it.
pub(super) fn message(template: &str, text: &str) -> String {
    let counted: &dyn Fn(&str) -> String = if Language::current() == Language::Portuguese {
        &portuguese::counted_value
    } else {
        &chinese::counted_value
    };
    from_template(Language::current(), template, text, counted).unwrap_or_else(|| text.to_owned())
}

/// `text`, the English `template` with its values in, as `language` says it, each value as
/// `value` says it; none in English, or when the language has no translation of `template`, or
/// `text` does not fit it.
fn from_template(
    language: Language,
    template: &str,
    text: &str,
    value: &dyn Fn(&str) -> String,
) -> Option<String> {
    if language == Language::English {
        return None;
    }
    weave(template, translated(language, template)?, text, value)
}

/// `text`, the English `template` with its values in, said again from its `translation`, each
/// value as `value` says it; none when `text` does not fit `template`, or a value is empty,
/// or `translation` has not a place for every value.
fn weave(
    template: &str,
    translation: &str,
    text: &str,
    value: &dyn Fn(&str) -> String,
) -> Option<String> {
    let values = fill_in(&blank(template), text)?;
    let translation = blank(translation);
    let mut out = String::new();
    for (k, piece) in translation.split("{}").enumerate() {
        if k > 0 {
            out.push_str(&value(values.get(k - 1)?));
        }
        out.push_str(piece);
    }
    Some(out)
}

/// How many characters a template has of its own, past its placeholders: the most particular
/// template of a language is tried first.
fn own_words(template: &str) -> usize {
    blank(template)
        .chars()
        .filter(|c| *c != '{' && *c != '}')
        .count()
}

/// `template` as [`fill_in`] matches it: every placeholder, whatever its format, as `{}`, and
/// a brace `format!` escapes, single.
fn blank(template: &str) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template.chars().peekable();
    while let Some(c) = rest.next() {
        match (c, rest.peek()) {
            ('{', Some('{')) | ('}', Some('}')) => {
                rest.next();
                out.push(c);
            }
            ('{', _) => {
                // Past the brace that closes the placeholder, and any a width or precision opens.
                let mut depth = 1;
                for c in rest.by_ref() {
                    match c {
                        '{' => depth += 1,
                        '}' => depth -= 1,
                        _ => {}
                    }
                    if depth == 0 {
                        break;
                    }
                }
                out.push_str("{}");
            }
            _ => out.push(c),
        }
    }
    out
}

/// A message with values in the language the interface is shown in, for text drawn where no
/// `Language` value is at hand: as `format!` writes it in English, then again from the
/// translation of the same format string, which keeps a `{}` for every value, in the same
/// order. A text without a value is [`tr_ui`]. A value is written as `format!` takes it, a
/// name in braces included.
///
/// ```text
/// ui.label(i18n::trf!("{} panels · {} seams", panels, seams));
/// ui.label(i18n::trf!("Final sample failed: {error}"));
/// ```
macro_rules! trf {
    ($template:literal $($arg:tt)*) => {
        $crate::fitting_editor::i18n::message($template, &format!($template $($arg)*))
    };
}
pub(crate) use trf;

fn spanish(text: &str) -> Option<&'static str> {
    if let Some(es) = super::grading_ui::spanish(text) {
        return Some(es);
    }
    if let Some(es) = super::home::spanish(text) {
        return Some(es);
    }
    if let Some(es) = ux_spanish(text) {
        return Some(es);
    }
    Some(match text {
        "File" => "Archivo",
        "Edit" => "Editar",
        "3D Garment" => "Prenda 3D",
        "2D Pattern" => "Patrón 2D",
        "Sewing" => "Costura",
        "Materials" => "Materiales",
        "Avatar" => "Avatar",
        "Animation" => "Animación",
        "Animation editor" => "Editor de animación",
        "Record" => "Grabar",
        "Delete animation" => "Borrar animación",
        "Video capture…" => "Captura de vídeo…",
        "To the start" => "Al inicio",
        "Play" => "Reproducir",
        "Pause" => "Pausa",
        "frame" => "fotograma",
        "frames" => "fotogramas",
        "Playback speed" => "Velocidad de reproducción",
        "Loop" => "Bucle",
        "Set key" => "Poner clave",
        "Key the pose being edited in the Pose window, or the avatar's pose, at this time" => {
            "Pone como clave en este instante la pose que se edita en la ventana Pose o, si no, la del avatar"
        }
        "Delete key" => "Borrar clave",
        "Walk in place" => "Caminar en el sitio",
        "Raise arms" => "Subir los brazos",
        "Wave" => "Saludar",
        "Twist" => "Girar el torso",
        "Use motion" => "Usar movimiento",
        "Replace the keys with this motion, starting from the avatar's pose" => {
            "Sustituye las claves por este movimiento, a partir de la pose del avatar"
        }
        "Add marker" => "Añadir marcador",
        "Frames recorded per second" => "Fotogramas grabados por segundo",
        "Stop" => "Detener",
        "Simulate the cloth while the avatar moves, from the drape as it is now" => {
            "Simula la tela mientras el avatar se mueve, desde el drapeado actual"
        }
        "Take" => "Toma",
        "Clear take" => "Borrar toma",
        "T-shirt from measurements…" => "Camiseta por medidas…",
        "MDD cache…" => "Caché MDD…",
        "MDD cache (Maya/3ds Max)…" => "Caché MDD (Maya/3ds Max)…",
        "Render" => "Render",
        "Display" => "Mostrar",
        "Settings" => "Ajustes",
        "Window" => "Ventana",
        "Help" => "Ayuda",
        // macOS menu bar: the application menu and the entries opened as windows.
        "About FashionCraft" => "Acerca de FashionCraft",
        "Settings…" => "Ajustes…",
        "Services" => "Servicios",
        "Hide FashionCraft" => "Ocultar FashionCraft",
        "Hide Others" => "Ocultar otros",
        "Show All" => "Mostrar todo",
        "Quit FashionCraft" => "Salir de FashionCraft",
        "Files & formats…" => "Archivos y formatos…",
        "Presentation…" => "Presentación…",
        "Presentation" => "Presentación",
        "FreeSewing terms of use" => "Condiciones de uso de FreeSewing",
        // Tool lists of the 2D and 3D tool rows.
        "Simulating" => "Simulando",
        "Ready" => "Listo",
        "Seams of this piece" => "Costuras de esta pieza",
        "Render quality (3D view)" => "Calidad de render (vista 3D)",
        "Smooth edges" => "Bordes suaves",
        "Soft ground shadow" => "Sombra suave en el suelo",
        "Floor grid" => "Cuadrícula del suelo",
        "Show trims and pins" => "Mostrar avíos y alfileres",
        "Maps" => "Mapas",
        "Properties" => "Propiedades",
        "Property editor" => "Editor de propiedades",
        "Design" => "Diseño",
        "Search commands" => "Buscar comandos",
        "Space" => "Espacio",
        "No trims yet: add them from the 2D tool row." => {
            "Aún no hay avíos: añádelos desde la fila de herramientas 2D."
        }
        "No graphics yet." => "Aún no hay gráficos.",
        "Fabric type" => "Tipo de tejido",
        "Particle distance (mm)" => "Distancia entre partículas (mm)",
        // Properties › Piece › Seams.
        "Name" => "Nombre",
        "Joins" => "Une",
        "Type" => "Tipo",
        "Seam" => "Costura",
        "Side A" => "Lado A",
        "Side B" => "Lado B",
        "segments" => "segmentos",
        "More tools" => "Más herramientas",
        "Shape by size" => "Forma por medidas",
        "Shape by size…" => "Forma por medidas…",
        "Select" => "Seleccionar",
        "Select with" => "Seleccionar con",
        "More tools: the corner triangle or a right-click" => {
            "Más herramientas: el triángulo de la esquina o clic derecho"
        }
        "New project" => "Nuevo proyecto",
        "Open project…" => "Abrir proyecto…",
        "Open" => "Abrir",
        "Garment…" => "Prenda…",
        "Trim…" => "Avío…",
        "Avatar…" => "Avatar…",
        "Pose…" => "Pose…",
        "Scene and props…" => "Escena y objetos…",
        "Add" => "Añadir",
        "Project…" => "Proyecto…",
        "Save project" => "Guardar proyecto",
        "Save as" => "Guardar como",
        "Import" => "Importar",
        "SVG patterns…" => "Patrones SVG…",
        "DXF patterns…" => "Patrones DXF…",
        "OBJ…" => "OBJ…",
        "FBX…" => "FBX…",
        "glTF…" => "glTF…",
        "Alembic…" => "Alembic…",
        "USD…" => "USD…",
        "Point cache…" => "Caché de puntos…",
        "Python script…" => "Script de Python…",
        "Export" => "Exportar",
        "Session files (OBJ, patterns, previews)" => {
            "Archivos de la sesión (OBJ, patrones, vistas previas)"
        }
        "OBJ (selected)…" => "OBJ (selección)…",
        "glTF / GLB…" => "glTF / GLB…",
        "OBJ sequence…" => "Secuencia OBJ…",
        "Snapshot" => "Captura",
        "2D patterns at 1:1…" => "Patrones 2D a escala 1:1…",
        "3D view…" => "Vista 3D…",
        "Recover snapshot…" => "Recuperar instantánea…",
        "Garment templates…" => "Plantillas de prendas…",
        "Examples" => "Ejemplos",
        "T-shirt" => "Camiseta",
        "Dress" => "Vestido",
        "Undo" => "Deshacer",
        "Redo" => "Rehacer",
        "Delete" => "Borrar",
        "Copy" => "Copiar",
        "Paste" => "Pegar",
        "Select all" => "Seleccionar todo",
        "Select all seams" => "Seleccionar todas las costuras",
        "Invert selection" => "Invertir selección",
        "Lock" => "Bloquear",
        "Lock selected pieces" => "Bloquear piezas seleccionadas",
        "Lock all pieces" => "Bloquear todas las piezas",
        "Unlock all pieces" => "Desbloquear todas las piezas",
        "Lock internal lines" => "Bloquear líneas internas",
        "Unlock internal lines" => "Desbloquear líneas internas",
        "Simulate" => "Simular",
        "Advance one step" => "Avanzar un paso",
        "High-resolution garment" => "Prenda en alta resolución",
        "Low-resolution garment" => "Prenda en baja resolución",
        "Custom resolution…" => "Resolución personalizada…",
        "Pieces" => "Piezas",
        "Archive" => "Archivar",
        "Deactivate" => "Desactivar",
        "Deactivate with seams" => "Desactivar con sus costuras",
        "Activate" => "Activar",
        "Freeze" => "Congelar",
        "Unfreeze" => "Descongelar",
        "Strengthen" => "Reforzar",
        "Solidify" => "Solidificar",
        "Flip normals" => "Invertir normales",
        "Convert to quads" => "Convertir a cuadriláteros",
        "Convert to triangles" => "Convertir a triángulos",
        "Superimpose over" => "Superponer encima",
        "Superimpose under" => "Superponer debajo",
        "Superimpose side" => "Superponer al lado",
        "Move in 3D" => "Mover en 3D",
        "Rotate in 3D" => "Girar en 3D",
        "Grab cloth" => "Agarrar tela",
        "Select mesh (brush)" => "Seleccionar malla (pincel)",
        "Select mesh (box)" => "Seleccionar malla (caja)",
        "Select mesh (lasso)" => "Seleccionar malla (lazo)",
        "Pins" => "Alfileres",
        "Pin (box)" => "Alfiler (caja)",
        "Pin (lasso)" => "Alfiler (lazo)",
        "Attach all pins to avatar" => "Fijar todos los alfileres al avatar",
        "Detach all pins from avatar" => "Soltar todos los alfileres del avatar",
        "Style lines" => "Líneas de estilo",
        "3D pen" => "Lápiz 3D",
        "Fold arrangement" => "Colocación doblada",
        "Reset 2D arrangement (all)" => "Restablecer colocación 2D (todo)",
        "Reset 3D arrangement (all)" => "Restablecer colocación 3D (todo)",
        "Reset 3D arrangement (selected)" => "Restablecer colocación 3D (selección)",
        "Re-drape 3D arrangement" => "Volver a drapear la colocación 3D",
        "Garment measurements" => "Medidas de la prenda",
        "Linear measure" => "Medida lineal",
        "Circumference measure" => "Medida de contorno",
        "Tear" => "Rasgar",
        "Edit tears" => "Editar rasgados",
        "Tear seam" => "Rasgar costura",
        "Mark simulation issue" => "Marcar problema de simulación",
        "Transform pattern" => "Transformar patrón",
        "Duplicate piece" => "Duplicar pieza",
        "Add point / split line" => "Añadir punto / dividir línea",
        "Smooth curve" => "Suavizar curva",
        "Cut and extend" => "Cortar y extender",
        "Create" => "Crear",
        "Back to before this message" => "Volver a antes de este mensaje",
        "This piece" => "Esta pieza",
        "This job is getting long:" => "Este trabajo se está alargando:",
        "of the model's time" => "de tiempo del modelo",
        "Nothing is on the body yet." => "Aún no hay nada simulado sobre el cuerpo.",
        "Not simulated for" => "Sin simular desde hace",
        "A simpler way is often quicker: start from the drafted garment, simulate it and adjust it, the details after." => {
            "Una forma más simple suele ir más rápido: partir de la prenda base, simularla y ajustarla, y los detalles después."
        }
        "Ask for the simpler way" => "Pedir la forma más simple",
        "It stops after this step and then gets that request" => {
            "Se detiene tras este paso y luego recibe ese pedido"
        }
        "Let it go on" => "Dejar que siga",
        "Do it the simpler way: start from the drafted garment, simulate it and show it to me; we add the details after." => {
            "Hazlo de la forma más simple: parte de la prenda base, simúlala y enséñamela; los detalles los añadimos después."
        }
        "to the avatar's measurements" => "a las medidas del avatar",
        "settings" => "ajustes",
        "a T-shirt" => "una camiseta",
        "a shirt" => "una camisa",
        "a dress" => "un vestido",
        "a skirt" => "una falda",
        "trousers" => "un pantalón",
        "Light woven cotton" => "Algodón ligero",
        "Cotton-blend jersey" => "Punto de algodón",
        "Thick woven wool" => "Lana gruesa",
        "Denim" => "Denim",
        "Thick nappa leather" => "Napa gruesa",
        "Light silk" => "Seda ligera",
        "Linen" => "Lino",
        "Nylon ripstop" => "Nailon ripstop",
        "Stretch knit / Lycra" => "Punto elástico / Lycra",
        "white" => "blanco",
        "ivory" => "marfil",
        "cream" => "crema",
        "beige" => "beige",
        "camel" => "camel",
        "light grey" => "gris claro",
        "grey" => "gris",
        "charcoal" => "gris marengo",
        "black" => "negro",
        "navy" => "azul marino",
        "blue" => "azul",
        "light blue" => "celeste",
        "teal" => "verde azulado",
        "green" => "verde",
        "olive" => "verde oliva",
        "khaki" => "caqui",
        "yellow" => "amarillo",
        "mustard" => "mostaza",
        "orange" => "naranja",
        "red" => "rojo",
        "burgundy" => "burdeos",
        "pink" => "rosa",
        "fuchsia" => "fucsia",
        "purple" => "morado",
        "lilac" => "lila",
        "brown" => "marrón",
        "The connection failed; trying again" => "Falló la conexión; lo intento otra vez",
        "Could not reach the model after 3 tries:" => {
            "No se pudo llegar al modelo tras 3 intentos:"
        }
        "Check the connection, then write \"continue\" to go on from here." => {
            "Revisa la conexión y escribe «sigue» para continuar desde aquí."
        }
        "more in the steps" => "más en los pasos",
        "What shall we do?" => "¿Qué hacemos?",
        "there is no garment yet" => "aún no hay prenda",
        "there is a garment of" => "hay una prenda de",
        "there is a skirt of" => "hay una falda de",
        "there are trousers of" => "hay un pantalón de",
        "there is a shirt of" => "hay una camisa de",
        "In" => "En",
        "this project" => "este proyecto",
        "on the avatar" => "en el avatar",
        "Ask for a change, a new garment or a check." => {
            "Pide un cambio, una prenda nueva o una revisión."
        }
        "For this project" => "Para este proyecto",
        "Draft a skirt for this avatar" => "Traza una falda para este avatar",
        "Draft a shirt for this avatar" => "Traza una camisa para este avatar",
        "Make a garment from a photo" => "Haz una prenda a partir de una foto",
        "What can you do here?" => "¿Qué puedes hacer aquí?",
        "Make a shirt to go with this skirt" => "Hazle una camisa que vaya con esta falda",
        "Make a shirt to go with these trousers" => "Hazle una camisa que vaya con este pantalón",
        "Make a skirt to go with this shirt" => "Hazle una falda que vaya con esta camisa",
        "Make a garment to go with this one" => "Hazle una prenda que vaya con esta",
        "Check seams, strain and pressure" => "Revisa costuras, tensión y presión",
        "Grade it to sizes S, M and L" => "Pásala a talla S, M y L",
        "Show me the size chart" => "Muéstrame la tabla de tallas",
        "Make it from a photo" => "Hazla a partir de una foto",
        "Remembered for this project" => "Recuerda de este proyecto",
        "One note per line: who it is for, sizes, fabrics, the workshop's rules" => {
            "Una nota por línea: para quién es, tallas, telas, las reglas del taller"
        }
        "Save notes" => "Guardar notas",
        "Nothing yet. What you or the assistant note here goes to every conversation about this project." => {
            "Nada aún. Lo que anotéis aquí tú o el asistente va a cada conversación de este proyecto."
        }
        "Edit project notes" => "Editar notas del proyecto",
        "Each project also keeps its own notes, read at the start too." => {
            "Además, cada proyecto guarda sus propias notas, que también se leen al empezar."
        }
        "Noting for the project" => "Anotando en el proyecto",
        "Who answers" => "Quién responde",
        "Ready to use" => "Listo para usar",
        "Automatic" => "Automático",
        "Always the same" => "Siempre el mismo",
        "Simple steps" => "Pasos simples",
        "New garments and fixes" => "Prendas nuevas y arreglos",
        "Changing a colour does not need the large model; drawing a garment does." => {
            "Cambiar un color no necesita el modelo grande; dibujar una prenda sí."
        }
        "Instructions" => "Instrucciones",
        "Permissions" => "Permisos",
        "Limits and usage" => "Límites y uso",
        "Own instructions" => "Instrucciones propias",
        "Defaults" => "Valores por defecto",
        "Permissions, review, pictures, spend cap and Automatic as they come; the connection and your instructions stay" => {
            "Permisos, revisión, capturas, tope de gasto y Automático como vienen; la conexión y tus instrucciones se quedan"
        }
        "They go at the start of every conversation, in every project." => {
            "Van al principio de cada conversación, en todos los proyectos."
        }
        "For example: I work for a school uniform workshop. Measure in centimetres and use sizes by age. Ask me the size before exporting." => {
            "Por ejemplo: trabajo para un taller de uniformes escolares. Mide en centímetros y usa tallas por edad. Pregúntame la talla antes de exportar."
        }
        "What it does inside the project is undone with Undo. What leaves the project is not." => {
            "Lo que hace dentro del proyecto se deshace con Deshacer. Lo que sale del proyecto, no."
        }
        "Edit patterns and garments" => "Editar patrones y prendas",
        "Drawing, sewing, changing fabrics and colours" => {
            "Dibujar, coser, cambiar telas y colores"
        }
        "Simulate and take pictures" => "Simular y hacer capturas",
        "Moves the cloth; does not change the pattern" => "Mueve la tela; no cambia el patrón",
        "Read what you attach" => "Leer lo que adjuntas",
        "Photos, tables, PDF, DXF and SVG" => "Fotos, tablas, PDF, DXF y SVG",
        "Save the project" => "Guardar el proyecto",
        "Overwrites the project's file" => "Sobrescribe el archivo del proyecto",
        "Export and write files" => "Exportar y escribir archivos",
        "OBJ, glTF, pictures, outside the project" => "OBJ, glTF, imágenes, fuera del proyecto",
        "Without asking" => "Sin preguntar",
        "Ask first" => "Preguntar antes",
        "Never" => "Nunca",
        "of your plan's limit" => "del límite de tu plan",
        "of the model's context" => "del contexto del modelo",
        "Nothing used yet in this conversation" => "Nada usado aún en esta conversación",
        "This conversation" => "Esta conversación",
        "tokens" => "tokens",
        "Pictures" => "Capturas",
        "After each simulation" => "Después de cada simulación",
        "Only when needed" => "Solo cuando hacen falta",
        "Spend cap" => "Tope de gasto",
        "per conversation · API key only" => "por conversación · solo con clave de API",
        "It stops a conversation once it has cost this much, from published prices; 0: no cap" => {
            "Detiene la conversación cuando ha costado esto, según los precios publicados; 0: sin tope"
        }
        "Open the Assistant's settings" => "Abrir los ajustes del asistente",
        "Auto" => "Auto",
        "A small model for simple steps, a large one for new garments and fixes" => {
            "Un modelo pequeño para pasos simples, uno grande para prendas nuevas y arreglos"
        }
        "This conversation reached its spend cap" => "Esta conversación llegó a su tope de gasto",
        "Start a new chat, or raise the cap in Settings › Limits and usage." => {
            "Empieza un chat nuevo o sube el tope en Ajustes › Límites y uso."
        }
        "Spend cap reached" => "Tope de gasto alcanzado",
        "it stops after this step." => "se detiene tras este paso.",
        "Change the project" => "Cambiar el proyecto",
        "Simulate or take a picture" => "Simular o hacer una captura",
        "Open what you attached" => "Abrir lo que adjuntaste",
        "Save the project on your computer" => "Guardar el proyecto en tu ordenador",
        "Save a file on your computer" => "Guardar un archivo en tu ordenador",
        "Outside the project: Undo does not delete it." => {
            "Fuera del proyecto: Deshacer no lo borra."
        }
        "Undo takes it back." => "Deshacer lo revierte.",
        "Allow" => "Permitir",
        "Always in this project" => "Siempre en este proyecto",
        "It stops asking for this kind of step in this project until FashionCraft closes" => {
            "Deja de preguntar por este tipo de paso en este proyecto hasta que cierres FashionCraft"
        }
        "No" => "No",
        "Allowed" => "Permitido",
        "Allowed in this project" => "Permitido en este proyecto",
        "Not allowed" => "No permitido",
        "Paused after" => "Pausa después de",
        "steps" => "pasos",
        "Look at how it goes in the 3D view. You can go on, tell it something else or go back." => {
            "Mira cómo va en la vista 3D. Puedes seguir, decirle otra cosa o volver atrás."
        }
        "Back to before the pause" => "Volver a antes de la pausa",
        "Put the project back as it was before these steps (Undo brings them back)" => {
            "Devuelve el proyecto a como estaba antes de estos pasos (Deshacer los recupera)"
        }
        "Or tell it something else (Enter sends)" => "O dile otra cosa (Intro envía)",
        "What it may do without asking is chosen in Settings › Permissions." => {
            "Qué puede hacer sin preguntar se elige en Ajustes › Permisos."
        }
        "Write the next instruction; it goes when this ends" => {
            "Escribe la siguiente indicación; sale cuando termine"
        }
        "Stop ends after the step in progress; what is done is undone with ⌘Z." => {
            "Detener para después del paso en curso; lo hecho se deshace con ⌘Z."
        }
        "Stop ends after the step in progress; what is done is undone with Ctrl+Z." => {
            "Detener para después del paso en curso; lo hecho se deshace con Ctrl+Z."
        }
        "Next, when this ends:" => "Después, al terminar:",
        "Take it back into the box" => "Devolverlo a la caja",
        "These pieces" => "Estas piezas",
        "Take the piece off the message" => "Quitar la pieza del mensaje",
        "Write, or paste a picture with ⌘V (Enter sends)" => {
            "Escribe, o pega una imagen con ⌘V (Intro envía)"
        }
        "Write, or paste a picture with Ctrl+V (Enter sends)" => {
            "Escribe, o pega una imagen con Ctrl+V (Intro envía)"
        }
        "Every change is undone with Undo (⌘Z)." => "Cada cambio se deshace con Deshacer (⌘Z).",
        "Every change is undone with Undo (Ctrl+Z)." => {
            "Cada cambio se deshace con Deshacer (Ctrl+Z)."
        }
        "Attach" => "Adjuntar",
        "Put the project back as it was before this message (Undo brings it back)" => {
            "Deja el proyecto como estaba antes de este mensaje (Deshacer lo recupera)"
        }
        "Project put back to before" => "Proyecto devuelto a antes de",
        "Project put back to before that message" => "Proyecto devuelto a antes de ese mensaje",
        "Checking the garment" => "Revisando la prenda",
        "Turning the view" => "Girando la vista",
        "Setting a sleeve" => "Montando una manga",
        "Adding a detail" => "Añadiendo un detalle",
        "Adding buttons" => "Añadiendo botones",
        "Laying a trim" => "Colocando un adorno",
        "Placing a graphic" => "Colocando un gráfico",
        "Attaching a 3D prop" => "Fijando un objeto 3D",
        "Adding a line" => "Añadiendo una línea",
        "Bending a segment" => "Curvando un tramo",
        "Moving a piece" => "Moviendo una pieza",
        "Measuring" => "Midiendo",
        "Reading the guide" => "Consultando la guía",
        "Looking up tools" => "Buscando herramientas",
        "Editing the pattern" => "Editando el patrón",
        "Strain" => "Tensión",
        "on" => "en",
        "Tight:" => "Aprieta",
        "Still moving: simulate longer" => "Aún se mueve: simula más",
        "of" => "de",
        "step in the project" => "paso en el proyecto",
        "steps in the project" => "pasos en el proyecto",
        "Plan" => "Plan",
        "done" => "hechos",
        "seams closed" => "costuras cerradas",
        "Nothing inside the body" => "Nada dentro del cuerpo",
        "Review after simulating" => "Revisión después de simular",
        "Default" => "Predeterminado",
        "waiting for your answer" => "espera tu respuesta",
        "Assistant settings" => "Ajustes del asistente",
        "Copy the conversation" => "Copiar la conversación",
        "Other…" => "Otro…",
        "Close the Assistant" => "Cerrar el asistente",
        "Open the Assistant" => "Abrir el asistente",
        "Open the Assistant; it is thinking" => "Abrir el asistente; está pensando",
        "Open the Assistant; it is working" => "Abrir el asistente; está trabajando",
        "Open the Assistant; it is waiting for your answer" => {
            "Abrir el asistente; espera tu respuesta"
        }
        "Replace" => "Reemplazar",
        "Wear it over the garment on the board, which stays (simulate that one first)" => {
            "Ponerla encima de la prenda del tablero, que se queda (simula esa primero)"
        }
        "This takes every piece off the board; unsaved changes are lost." => {
            "Esto quita todas las piezas del tablero; los cambios sin guardar se pierden."
        }
        "The garment on the board is still laid out flat: simulate it first, then add this one over it" => {
            "La prenda del tablero sigue extendida en plano: simúlala primero y luego añade esta encima"
        }
        "Added over the garment on the board, on an outer layer: simulate to drape it" => {
            "Añadida encima de la prenda del tablero, en una capa exterior: simula para que caiga"
        }
        "Polygon" => "Polígono",
        "Freehand" => "A mano alzada",
        "Rectangle" => "Rectángulo",
        "Ellipse" => "Elipse",
        "Arc sector" => "Sector de arco",
        "Spiral" => "Espiral",
        "Internal polygon or line" => "Polígono o línea interna",
        "Internal rectangle" => "Rectángulo interno",
        "Internal ellipse" => "Elipse interna",
        "Dart" => "Pinza",
        "Trace" => "Calcar",
        "Measure on the board" => "Medir en el tablero",
        "Pleats" => "Pliegues",
        "Single pleat" => "Pliegue simple",
        "Pleat sewing" => "Costura de pliegues",
        "Auto fit" => "Ajuste automático",
        "Segment sewing" => "Costura por segmento",
        "Free sewing" => "Costura libre",
        "M:N segment sewing" => "Costura M:N por segmento",
        "M:N free sewing" => "Costura M:N libre",
        "Auto sewing" => "Costura automática",
        "Check sewing length" => "Comprobar la longitud de costura",
        "Activate all seams" => "Activar todas las costuras",
        "Texture" => "Textura",
        "Edit texture (2D)" => "Editar textura (2D)",
        "Edit texture (3D)" => "Editar textura (3D)",
        "Refresh textures" => "Actualizar texturas",
        "Graphics" => "Gráficos",
        "Transform graphic" => "Transformar gráfico",
        "Graphic on the selected piece…" => "Gráfico en la pieza seleccionada…",
        "Graphic on the 3D garment" => "Gráfico en la prenda 3D",
        "Buttons" => "Botones",
        "Button" => "Botón",
        "Buttonhole" => "Ojal",
        "Fasten buttons" => "Abrochar botones",
        "Zipper" => "Cremallera",
        "Piping" => "Vivo",
        "Tape" => "Cinta",
        "Topstitch" => "Pespunte",
        "Segment topstitch" => "Pespunte por segmento",
        "Free topstitch" => "Pespunte libre",
        "Seamline topstitch" => "Pespunte en la costura",
        "Puckering" => "Fruncido",
        "Steam" => "Vapor",
        "Seam taping" => "Cinta de costura",
        "Delete avatar" => "Borrar avatar",
        "Delete scene and props" => "Borrar escena y objetos",
        "Avatar measurements" => "Medidas del avatar",
        "Tape measure" => "Cinta métrica",
        "Height measure" => "Medida de altura",
        "Play animation" => "Reproducir animación",
        "Avatar editor…" => "Editor de avatar…",
        "High-quality 3D view" => "Vista 3D de alta calidad",
        "Technical view" => "Vista técnica",
        "Viewpoint" => "Punto de vista",
        "Front" => "Frente",
        "Three-quarter, avatar's left" => "Tres cuartos, lado izquierdo del avatar",
        "Back" => "Espalda",
        "Avatar's right side" => "Lado derecho del avatar",
        "Avatar's left side" => "Lado izquierdo del avatar",
        "Top" => "Arriba",
        "Bottom" => "Abajo",
        "Three-quarter, avatar's right" => "Tres cuartos, lado derecho del avatar",
        "Frame selection" => "Encuadrar la selección",
        "3D garment" => "Prenda 3D",
        "Show garment" => "Mostrar prenda",
        "Show pins" => "Mostrar alfileres",
        "Show piece names" => "Mostrar nombres de piezas",
        "Show internal lines" => "Mostrar líneas internas",
        "Show graphics" => "Mostrar gráficos",
        "Show trims" => "Mostrar avíos",
        "Show avatar" => "Mostrar avatar",
        "Show arrangement points" => "Mostrar puntos de colocación",
        "Show joints" => "Mostrar articulaciones",
        "Garment style" => "Estilo de la prenda",
        "Textured with thickness" => "Con textura y grosor",
        "Textured" => "Con textura",
        "Plain colour" => "Color liso",
        "Translucent" => "Translúcida",
        "Random piece colours" => "Colores aleatorios por pieza",
        "Fit maps" => "Mapas de ajuste",
        "Strain map" => "Mapa de deformación",
        "Stress map" => "Mapa de tensión",
        "Pressure map" => "Mapa de presión",
        "Isolate selection" => "Aislar la selección",
        "Gizmo" => "Gizmo",
        "Screen axes" => "Ejes de pantalla",
        "Local axes" => "Ejes locales",
        "World axes" => "Ejes globales",
        "2D snapping" => "Ajuste en 2D",
        "Smart guides" => "Guías inteligentes",
        "Snap to pattern" => "Ajustar al patrón",
        "Snap to grid" => "Ajustar a la rejilla",
        "Grid properties…" => "Propiedades de la rejilla…",
        "Camera properties…" => "Propiedades de la cámara…",
        "Simulation properties…" => "Propiedades de la simulación…",
        "Language" => "Idioma",
        "English" => "English",
        "Español" => "Español",
        "Preferences…" => "Preferencias…",
        "Split view" => "Vista dividida",
        "3D only" => "Solo 3D",
        "2D only" => "Solo 2D",
        "Properties inspector" => "Inspector de propiedades",
        "Library" => "Biblioteca",
        "Object browser" => "Navegador de objetos",
        "History" => "Historial",
        "Reset layout" => "Restablecer la distribución",
        "User manual" => "Manual de usuario",
        "What's new" => "Novedades",
        "Select and move" => "Seleccionar y mover",
        "Grab cloth · pins and tacks" => "Agarrar tela · alfileres e hilvanes",
        "Keyboard map" => "Mapa de teclas",
        "Tool rail" => "Barra lateral de herramientas",
        "Workspace profiles…" => "Perfiles del espacio de trabajo…",
        "Compatible" => "Compatible",
        "FashionCraft classic" => "FashionCraft clásico",
        "Cut and sew along line" => "Cortar y coser por la línea",
        "Replace outline with shape" => "Reemplazar contorno por la forma",
        "Slash and spread along line" => "Abrir y separar por la línea",
        "Merge pieces along seam" => "Fusionar las piezas por la costura",
        "Unfold across segment" => "Desdoblar por el segmento",
        "Extend line to outline" => "Prolongar la línea hasta el contorno",
        "Diamond dart" => "Pinza rombo",
        "Rest pose" => "Pose de reposo",
        "Commands…" => "Órdenes…",
        "⏸ Pause" => "⏸ Pausa",
        "▶ Sew and simulate" => "▶ Coser y simular",
        "▶ Simulate" => "▶ Simular",
        "3D GARMENT" => "PRENDA 3D",
        "2D PATTERNS" => "PATRONES 2D",
        "PROPERTIES" => "PROPIEDADES",
        // Inspector, windows and tool rows.
        "180° is flat; less folds toward the pieces' front, more away from it" => {
            "180° es plano; menos dobla hacia la cara delantera de las piezas, más hacia el otro lado"
        }
        "1× is the original point spring strength. Higher values pull harder; collision limits still apply. Changes apply to the next drag." => {
            "1× es la fuerza original del muelle de punto. Valores mayores tiran más; los límites de colisión siguen valiendo. Los cambios valen desde el siguiente arrastre."
        }
        "2 m/s is a light breeze, 8 m/s a strong wind" => {
            "2 m/s es una brisa ligera, 8 m/s un viento fuerte"
        }
        "2D measurements" => "Medidas 2D",
        "2D ruler · two clicks · third click: new measurement · Esc: clear · Ctrl: no snap. Board distance, not a 3D surface tape." => {
            "Regla 2D · dos clics · tercer clic: medida nueva · Esc: borrar · Ctrl: sin imán. Distancia en el tablero, no una cinta sobre la superficie 3D."
        }
        "90° is perpendicular; smaller angles lean towards the end" => {
            "90° es perpendicular; ángulos menores se inclinan hacia el final"
        }
        "A 15 mm button at the middle of the piece" => "Un botón de 15 mm en el centro de la pieza",
        "A locked piece cannot be picked or box-selected on the 2D board; the 3D view still reaches it" => {
            "Una pieza bloqueada no se puede elegir ni seleccionar con caja en el tablero 2D; la vista 3D sí llega a ella"
        }
        "A new piece of the same fabric with this outline, next to this one" => {
            "Una pieza nueva de la misma tela con este contorno, junto a esta"
        }
        "A physical floor the cloth can rest on; starts under the avatar's feet" => {
            "Un suelo físico donde la tela puede apoyarse; empieza bajo los pies del avatar"
        }
        "A ratio > 1 adds ease. Adjust the initial placement, especially along a curve." => {
            "Una proporción > 1 añade holgura. Ajusta la colocación inicial, sobre todo a lo largo de una curva."
        }
        "A row of topstitching 4 mm inside this segment" => {
            "Una fila de pespunte 4 mm hacia dentro de este segmento"
        }
        "A spiral strip, e.g. for a ruffle or a cascade" => {
            "Una tira en espiral, p. ej. para un volante o una cascada"
        }
        "Active panel" => "Pieza activa",
        "Add as internal shape" => "Añadir como forma interna",
        "Add at board center" => "Añadir en el centro del tablero",
        "Add button" => "Añadir botón",
        "Add buttonhole" => "Añadir ojal",
        "Add collinear Bézier handles; the outline is unchanged" => {
            "Añadir tiradores Bézier alineados; el contorno no cambia"
        }
        "Add diamond dart" => "Añadir pinza rombo",
        "Add evenly spaced guides from this one" => "Añadir guías a intervalos iguales desde esta",
        "Add graphic…" => "Añadir gráfico…",
        "Add internal shape" => "Añadir forma interna",
        "Add line" => "Añadir línea",
        "Add object…" => "Añadir objeto…",
        "Add spiral at board center" => "Añadir espiral en el centro del tablero",
        "Air damping: how much the air slows the cloth down (1/s)" => {
            "Amortiguación del aire: cuánto frena el aire a la tela (1/s)"
        }
        "Align" => "Alinear",
        "Align to" => "Alinear a",
        "All pieces" => "Todas las piezas",
        "All seam samples" => "Todas las muestras de costura",
        "Allow different lengths · E" => "Permitir largos distintos · E",
        "Allow easing (different lengths)" => "Permitir embebido (largos distintos)",
        "Also leave their seams out of the simulation" => {
            "Dejar también sus costuras fuera de la simulación"
        }
        "Also points on straight lines, under" => "También puntos en tramos rectos, por debajo de",
        "An 18 mm buttonhole at the middle of the piece" => {
            "Un ojal de 18 mm en el centro de la pieza"
        }
        "An 8 mm zipper 6 mm inside this segment" => {
            "Una cremallera de 8 mm a 6 mm hacia dentro de este segmento"
        }
        "Anchors on joints estimated from the avatar's shape." => {
            "Anclas sobre articulaciones estimadas a partir de la forma del avatar."
        }
        "Angle" => "Ángulo",
        "Apply" => "Aplicar",
        "Apply and restart" => "Aplicar y reiniciar",
        "Apply dimensions" => "Aplicar medidas",
        "Apply fabric" => "Aplicar tela",
        "Apply point" => "Aplicar punto",
        "Apply target" => "Aplicar objetivo",
        "Apply to all panels" => "Aplicar a todas las piezas",
        "Arc sweep" => "Barrido del arco",
        "Arrange on body" => "Colocar sobre el cuerpo",
        "At the feet" => "En los pies",
        "Avatar colour" => "Color del avatar",
        "Avatar editor" => "Editor de avatar",
        "Avatar pose" => "Pose del avatar",
        "Avatar silhouette" => "Silueta del avatar",
        "Avatar · Shift+A" => "Avatar · Shift+A",
        "BACKGROUND IMAGE" => "IMAGEN DE FONDO",
        "Bending stiffness across the seam, times the fabric's" => {
            "Rigidez a la flexión a través de la costura, veces la de la tela"
        }
        "Bending stiffness of the crease, times the fabric's" => {
            "Rigidez a la flexión del pliegue, veces la de la tela"
        }
        "Boolean · A = active panel" => "Booleanas · A = pieza activa",
        "Both faces of the cloth, apart by the fabric's look thickness (1 mm without one), joined by a rim" => {
            "Las dos caras de la tela, separadas por el grosor visual de la tela (1 mm si no tiene), unidas por un canto"
        }
        "Both sides" => "Ambos lados",
        "Bring them back where they were, sewn to the pieces still on the board" => {
            "Devolverlas a donde estaban, cosidas a las piezas que siguen en el tablero"
        }
        "COMBINE TWO SELECTED PIECES" => "COMBINAR DOS PIEZAS SELECCIONADAS",
        "Cancel" => "Cancelar",
        "Cancel draft" => "Cancelar trazo",
        "Cancel · Esc" => "Cancelar · Esc",
        "Centre" => "Centro",
        "Centre of the piece" => "Centro de la pieza",
        "Change length" => "Cambiar largo",
        "Check initialization, then place (one undo step)" => {
            "Comprobar el arranque y colocar (un paso de deshacer)"
        }
        "Choose a boundary in either the 2D or 3D view." => {
            "Elige un borde en la vista 2D o en la 3D."
        }
        "Choose folder…" => "Elegir carpeta…",
        "Choose image…" => "Elegir imagen…",
        "Circle: H = W" => "Círculo: alto = ancho",
        "Clean up this piece" => "Limpiar esta pieza",
        "Clean view · hide all annotations" => "Vista limpia · ocultar todas las anotaciones",
        "Clear" => "Borrar",
        "Clear target" => "Borrar objetivo",
        "Click a point on the 2D board to edit its exact position." => {
            "Haz clic en un punto del tablero 2D para editar su posición exacta."
        }
        "Clicks and boxes on the board reach only the pieces" => {
            "Los clics y las cajas en el tablero solo llegan a las piezas"
        }
        "Clone as piece" => "Clonar como pieza",
        "Make this the outline" => "Usar como contorno",
        "Bake the look" => "Hornear el aspecto",
        "Quads" => "Cuadriláteros",
        "Weld seams" => "Soldar costuras",
        "Retopology" => "Retopología",
        "Each piece remeshed as quads of this size along its grain, lying on the drape; pieces stay apart" => {
            "Cada pieza rehecha con cuadriláteros de este tamaño a lo largo del hilo, sobre la caída de la tela; las piezas quedan separadas"
        }
        "Each seam's two edges joined vertex to vertex, so the pieces make one connected mesh; vertices are added where the two sides' meshes differ" => {
            "Los dos bordes de cada costura unidos vértice a vértice, para que las piezas formen una sola malla; se añaden vértices donde las mallas de los dos lados no coinciden"
        }
        "Neighbouring triangles joined into quads where they make a flat, convex, nearly rectangular one" => {
            "Triángulos vecinos unidos en cuadriláteros donde forman uno plano, convexo y casi rectangular"
        }
        "Colours, fabric textures and prints painted into one image, with every piece packed into it" => {
            "Colores, texturas de tejido y estampados pintados en una sola imagen, con todas las piezas dentro"
        }
        "Import static avatar" => "Importar avatar estático",
        "OBJ · glTF · GLB · VRM · STL · PLY · COLLADA · FBX · metres · Y-up" => {
            "OBJ · glTF · GLB · VRM · STL · PLY · COLLADA · FBX · metros · Y arriba"
        }
        "Choose a local static mesh. Animated glTF assets are not supported; skinned ones only as VRM avatars, in their bind pose." => {
            "Elige una malla estática local. Los glTF animados no se admiten; los que tienen piel, solo como avatares VRM, en su pose de unión."
        }
        "Authored patterns, seams, materials and placement are kept. Unfinished edits are discarded. Save your current drape first if you want to keep it." => {
            "Se conservan los patrones, costuras, materiales y la colocación. Las ediciones sin terminar se descartan. Guarda antes el drapeado actual si quieres conservarlo."
        }
        "Resets draped cloth and undo history." => {
            "Reinicia la tela drapeada y el historial de deshacer."
        }
        "Choose file…" => "Elegir archivo…",
        "Replace avatar" => "Sustituir el avatar",
        "VRM 1.0 avatar, read in its bind pose." => "Avatar VRM 1.0, leído en su pose de unión.",
        "VRM 0.x avatar, read in its bind pose and turned to face +Z." => {
            "Avatar VRM 0.x, leído en su pose de unión y girado para mirar a +Z."
        }
        "Skinning, blend shapes, spring bones and expressions are not imported." => {
            "No se importan la piel, las formas de mezcla, los huesos elásticos ni las expresiones."
        }
        "Static geometry only: normals, UVs, materials, textures, cameras and lights are not imported." => {
            "Solo geometría estática: no se importan normales, UV, materiales, texturas, cámaras ni luces."
        }
        "Import does not repair intersections, open surfaces or inconsistent winding. Check placement before simulating." => {
            "La importación no repara intersecciones, superficies abiertas ni orientación incoherente. Revisa la colocación antes de simular."
        }
        "Geometry only: materials, textures, skinning and animation are not read; skinned meshes are in their bind pose." => {
            "Solo geometría: no se leen materiales, texturas, piel ni animación; las mallas con piel quedan en su pose de unión."
        }
        "Trim segment" => "Recortar tramo",
        "Cut away" => "Recortar",
        "Remove this segment of the line; the parts on either side stay" => {
            "Quita este tramo de la línea; quedan las partes de cada lado"
        }
        "Open at segment" => "Abrir en el tramo",
        "Remove this segment of the shape, leaving it an open line" => {
            "Quita este tramo de la forma y la deja como línea abierta"
        }
        "Right" => "Derecha",
        "Both" => "Ambas",
        "Slash the piece along this line and turn the chosen part about where the line leaves the outline past its end, opening a wedge at its start" => {
            "Corta la pieza por esta línea y gira la parte elegida alrededor de donde la línea sale del contorno tras su final, abriendo una cuña en su inicio"
        }
        "Replace the piece's outline with this shape; what lies inside keeps its place" => {
            "Reemplaza el contorno de la pieza por esta forma; lo que queda dentro conserva su sitio"
        }
        "Closed internal shapes following the whole outline" => {
            "Formas internas cerradas que siguen todo el contorno"
        }
        "Cloth touching the avatar, in red" => "Tela que toca al avatar, en rojo",
        "FashionCraft project and template JSON" => "Proyecto FashionCraft y plantilla JSON",
        "Collecting physical-step history…" => "Reuniendo el historial de pasos físicos…",
        "Collision distance" => "Distancia de colisión",
        "Contact points" => "Puntos de contacto",
        "Copies" => "Copias",
        "Copy details" => "Copiar detalles",
        "Copy path" => "Copiar ruta",
        "Copy that piece's outline into this one, centred on Centre" => {
            "Copiar el contorno de esa pieza en esta, centrado en el Centro"
        }
        "Create a mirrored partner. Later shape edits update both pieces; undo restores both." => {
            "Crear una pareja reflejada. Los cambios de forma posteriores actualizan ambas piezas; deshacer restaura ambas."
        }
        "Create an independent mirrored copy" => "Crear una copia reflejada independiente",
        "Create and select an independent mirrored copy beside the source" => {
            "Crear y seleccionar una copia reflejada independiente junto a la original"
        }
        "Create and sew a ruffle" => "Crear y coser un volante",
        "Create folder" => "Crear carpeta",
        "Create panel" => "Crear pieza",
        "Curve points" => "Puntos de curva",
        "Curve the panel around the anchor axis, clearing the body across its width and height" => {
            "Curvar la pieza alrededor del eje del ancla, librando el cuerpo a lo ancho y a lo alto"
        }
        "Cut and sew along this line" => "Cortar y coser por esta línea",
        "Cut out as hole" => "Recortar como agujero",
        "Cut the line in two at this point" => "Partir la línea en dos en este punto",
        "DRAW IN 2D" => "DIBUJAR EN 2D",
        "Del removes the selected seam · Ctrl+Z restores it" => {
            "Supr quita la costura seleccionada · Ctrl+Z la restaura"
        }
        "Del removes the selected seam · Cmd+Z restores it" => {
            "Supr quita la costura seleccionada · Cmd+Z la restaura"
        }
        "Delete all" => "Borrar todo",
        "Delete all pins" => "Borrar todos los alfileres",
        "Delete line" => "Borrar línea",
        "Delete panel" => "Borrar pieza",
        "Delete point" => "Borrar punto",
        "Delete the seam" => "Borrar la costura",
        "Delete this seam only" => "Borrar solo esta costura",
        "Delete this view" => "Borrar esta vista",
        "Dimensions (mm)" => "Medidas (mm)",
        "Direction of the copies: 0° up, 90° right" => {
            "Dirección de las copias: 0° arriba, 90° derecha"
        }
        "Discard" => "Descartar",
        "Discard settings" => "Descartar ajustes",
        "Distance between the centres of neighbouring copies" => {
            "Distancia entre los centros de copias vecinas"
        }
        "Distance from the segment's start" => "Distancia desde el inicio del segmento",
        "Distance from the skin, measured along the anchor's outward direction" => {
            "Distancia desde la piel, medida en la dirección hacia fuera del ancla"
        }
        "Distribute" => "Distribuir",
        "Done" => "Hecho",
        "Downward acceleration; 9.81 on Earth, 0 for weightless cloth" => {
            "Aceleración hacia abajo; 9,81 en la Tierra, 0 para tela ingrávida"
        }
        "Drag a line on the board to move it with its group." => {
            "Arrastra una línea en el tablero para moverla con su grupo."
        }
        "Drag a new panel outline, release to preview, then Create panel" => {
            "Arrastra el contorno de una pieza nueva, suelta para previsualizar y luego Crear pieza"
        }
        "Drag an axis / ring · Shift: 15° angles · release: commit · Escape: cancel." => {
            "Arrastra un eje / anillo · Shift: ángulos de 15° · soltar: confirmar · Escape: cancelar."
        }
        "Drag out of a ruler to add one (Ctrl: the other axis); drop it back on a ruler to delete it" => {
            "Arrastra desde una regla para añadir una guía (Ctrl: el otro eje); suéltala en una regla para borrarla"
        }
        "Drag the cloth while it simulates" => "Arrastrar la tela mientras simula",
        "Drag the points or handles on the 2D plane." => {
            "Arrastra los puntos o tiradores en el plano 2D."
        }
        "Draw the first panel of a new garment; replaces the current garment when the contour is closed" => {
            "Dibuja la primera pieza de una prenda nueva; reemplaza la prenda actual al cerrar el contorno"
        }
        "Duplicate" => "Duplicar",
        "Earth" => "Tierra",
        "Ease · E" => "Embebido · E",
        "Edges" => "Bordes",
        "Edit either piece. Shape, curves, internal lines and grain update together on release. Placement and fabric stay independent." => {
            "Edita cualquiera de las dos piezas. Forma, curvas, líneas internas e hilo se actualizan juntos al soltar. Colocación y tela siguen siendo independientes."
        }
        "Edit ranges / chain…" => "Editar tramos / cadena…",
        "Elastic" => "Elástico",
        "Enter commits a pair · Ctrl+Enter commits a chain" => {
            "Intro confirma un par · Ctrl+Intro confirma una cadena"
        }
        "Enter commits a pair · Cmd+Enter commits a chain" => {
            "Intro confirma un par · Cmd+Intro confirma una cadena"
        }
        "Environment" => "Entorno",
        "Even" => "Uniforme",
        "Exact millimetre size; invalid values leave the document unchanged" => {
            "Medida exacta en milímetros; los valores no válidos dejan el documento igual"
        }
        "Explicitly allow unequal lengths. This changes correspondence, not the fabric's elasticity." => {
            "Permitir explícitamente largos distintos. Cambia la correspondencia, no la elasticidad de la tela."
        }
        "Export folder (files replaced on every export):" => {
            "Carpeta de exportación (los archivos se reemplazan en cada exportación):"
        }
        "Export report" => "Exportar informe",
        "Export…" => "Exportar…",
        "Extend to outline" => "Prolongar hasta el contorno",
        "F / Shift+wheel: direction · E: easing · Q: quick actions" => {
            "F / Shift+rueda: dirección · E: embebido · Q: acciones rápidas"
        }
        "F / Shift+wheel: flip direction · Esc: cancel" => {
            "F / Shift+rueda: invertir dirección · Esc: cancelar"
        }
        "Fabric · weight and stretch" => "Tela · peso y estiramiento",
        "Fasten each button to the nearest buttonhole on another piece" => {
            "Abrochar cada botón al ojal más cercano de otra pieza"
        }
        "Field of view" => "Campo de visión",
        "Fill" => "Rellenar",
        "Fill the hole back in, leaving an internal shape along its rim" => {
            "Volver a rellenar el agujero, dejando una forma interna a lo largo de su borde"
        }
        "Final accepted state" => "Estado final aceptado",
        "Fit tolerance" => "Tolerancia de ajuste",
        "Flat placement: this piece takes the shape of its pattern. The other pieces stay in place." => {
            "Colocación plana: esta pieza toma la forma de su patrón. Las demás piezas se quedan donde están."
        }
        "Flip · F" => "Invertir · F",
        "Floor" => "Suelo",
        "Floor height" => "Altura del suelo",
        "Fold" => "Pliegue",
        "Frame the panel" => "Encuadrar la pieza",
        "FreeSewing · parametric patterns" => "FreeSewing · patrones paramétricos",
        "Friction" => "Fricción",
        "From" => "Desde",
        "From the avatar" => "Desde el avatar",
        "From the file's units to metres" => "De las unidades del archivo a metros",
        "GPU compute" => "Cálculo en GPU",
        "Gap between neighbouring pieces" => "Separación entre piezas vecinas",
        "Garment colour" => "Color de la prenda",
        "Garment · Shift+C" => "Prenda · Shift+C",
        "Gather this line to a share of its cut length, like an elastic band sewn along it" => {
            "Fruncir esta línea a una parte de su largo de corte, como un elástico cosido a lo largo"
        }
        "Girths are taken around the torso: bust at the chest, the narrowest waist, the widest hip." => {
            "Los contornos se toman alrededor del tronco: pecho a la altura del pecho, la cintura más estrecha, la cadera más ancha."
        }
        "Go to this view; Restore comes back" => "Ir a esta vista; Restaurar vuelve",
        "Grab" => "Agarrar",
        "Gravity" => "Gravedad",
        "Grid" => "Cuadrícula",
        "Group with…" => "Agrupar con…",
        "Guides" => "Guías",
        "Height" => "Alto",
        "Hide the inspector · Window › Properties inspector shows it again" => {
            "Ocultar el inspector · Ventana › Inspector de propiedades lo vuelve a mostrar"
        }
        "Hold the selected pieces where they are and let other cloth pass through them; seams stay" => {
            "Mantener las piezas seleccionadas donde están y dejar que otra tela las atraviese; las costuras se quedan"
        }
        "Horizontal scale" => "Escala horizontal",
        "Include the avatar and scene objects" => "Incluir el avatar y los objetos de escena",
        "Indicative presets. Elasticity and bending must be calibrated on your fabric." => {
            "Preajustes orientativos. La elasticidad y la flexión deben calibrarse con tu tela."
        }
        "Industrial DXF, GLB export, animated avatars, USD, Alembic, FBX and PDF are not yet supported." => {
            "DXF industrial, exportar GLB, avatares animados, USD, Alembic, FBX y PDF aún no se admiten."
        }
        "Inspect jitter hotspots" => "Inspeccionar zonas de vibración",
        "Inspect problem faces" => "Inspeccionar caras con problemas",
        "Internal damping settles stretching and bending; the piece as a whole still moves freely." => {
            "La amortiguación interna asienta el estiramiento y la flexión; la pieza entera sigue moviéndose libremente."
        }
        "Internal lines from this segment" => "Líneas internas desde este segmento",
        "Internal shapes & holes" => "Formas internas y agujeros",
        "Interval" => "Intervalo",
        "Isolate selection · Shift+I" => "Aislar selección · Shift+I",
        "Keep B" => "Conservar B",
        "Keep adding edges, or Ctrl+Enter to apply" => {
            "Sigue añadiendo bordes, o Ctrl+Intro para aplicar"
        }
        "Keep adding edges, or Cmd+Enter to apply" => {
            "Sigue añadiendo bordes, o Cmd+Intro para aplicar"
        }
        "Keep the selected pieces in their current 3D shape: they still move and collide as a whole. Click again to release them" => {
            "Mantener las piezas seleccionadas con su forma 3D actual: siguen moviéndose y chocando en bloque. Vuelve a hacer clic para soltarlas"
        }
        "Keep this line from stretching, like a stay tape sewn along it" => {
            "Impedir que esta línea se estire, como una cinta de refuerzo cosida a lo largo"
        }
        "LOCK" => "BLOQUEO",
        "Lay the selected pieces on the inside of the pieces they are sewn to" => {
            "Poner las piezas seleccionadas por dentro de las piezas a las que van cosidas"
        }
        "Lay the selected pieces on the outside of the pieces they are sewn to" => {
            "Poner las piezas seleccionadas por fuera de las piezas a las que van cosidas"
        }
        "Layer" => "Capa",
        "Left" => "Izquierda",
        "Length" => "Largo",
        "Limit tension" => "Límite de tensión",
        "Line at" => "Línea en",
        "Line colour" => "Color de línea",
        "Line dragged points and pieces up with the points around them · Ctrl: off while held" => {
            "Alinear los puntos y piezas arrastrados con los puntos de alrededor · Ctrl: desactivado mientras se mantiene"
        }
        "Line width on screen" => "Grosor de línea en pantalla",
        "Linked copy" => "Copia enlazada",
        "Local capture only. Share the exported folder path to request debugging." => {
            "Captura solo local. Comparte la ruta de la carpeta exportada para pedir depuración."
        }
        "Lock all" => "Bloquear todo",
        "Lock selected" => "Bloquear seleccionadas",
        "Locked in 2D" => "Bloqueada en 2D",
        "MIRROR ACTIVE PIECE" => "REFLEJAR LA PIEZA ACTIVA",
        "Make avatar…" => "Hacer avatar…",
        "Make the library folder so you can drop files in it" => {
            "Crear la carpeta de la biblioteca para poder dejar archivos en ella"
        }
        "Make the two pieces meet at an angle across this seam, like a pressed collar or a turned facing" => {
            "Hacer que las dos piezas se encuentren en ángulo en esta costura, como un cuello planchado o una vista vuelta"
        }
        "Make this corner sharp" => "Hacer esta esquina viva",
        "Match length to the" => "Igualar el largo al",
        "Match up at" => "Casar en",
        "Merge the two pieces here" => "Fusionar aquí las dos piezas",
        "Mesh resolution" => "Resolución de malla",
        "Move" => "Mover",
        "Move (G)" => "Mover (G)",
        "Move 3D (G) / Rotate 3D (R) in the toolbar." => {
            "Mover 3D (G) / Rotar 3D (R) en la barra de herramientas."
        }
        "Move earlier in the chain" => "Mover antes en la cadena",
        "Move into pose" => "Pasar a la pose",
        "Move out" => "Mover hacia fuera",
        "Move this boundary to the target length, as one edit" => {
            "Llevar este borde al largo objetivo, en una sola edición"
        }
        "Move this point only; invalid contours and incompatible seams are rejected" => {
            "Mover solo este punto; los contornos no válidos y las costuras incompatibles se rechazan"
        }
        "Moves" => "Movimientos",
        "Multiple edges per side" => "Varios bordes por lado",
        "Negative values move the segment into the piece" => {
            "Los valores negativos meten el segmento en la pieza"
        }
        "New" => "Nuevo",
        "New sheet" => "Hoja nueva",
        "No objects yet." => "Aún no hay objetos.",
        "No saved views yet. They are stored with the project." => {
            "Aún no hay vistas guardadas. Se guardan con el proyecto."
        }
        "No seams. Sewing links two boundaries." => "No hay costuras. Coser une dos bordes.",
        "Normal" => "Normal",
        "Not grouped" => "Sin agrupar",
        "Now" => "Ahora",
        "Off the board and out of the simulation, kept with the project" => {
            "Fuera del tablero y de la simulación, guardadas con el proyecto"
        }
        "Offset" => "Desplazamiento",
        "Offset outline inwards" => "Desplazar el contorno hacia dentro",
        "One distinct colour per piece instead of the fabric colour" => {
            "Un color distinto por pieza en lugar del color de la tela"
        }
        "One object per piece" => "Un objeto por pieza",
        "Opacity" => "Opacidad",
        "Open material, weight and stretch for this piece" => {
            "Abrir material, peso y estiramiento de esta pieza"
        }
        "Open the website to generate a pattern from your measurements. FreeSewing / SVG import is planned; these links do not add pieces to the scene." => {
            "Abre la web para generar un patrón a partir de tus medidas. La importación de FreeSewing / SVG está prevista; estos enlaces no añaden piezas a la escena."
        }
        "Optimize this piece" => "Optimizar esta pieza",
        "Or click either canvas / press Enter to sew" => {
            "O haz clic en cualquiera de los lienzos / pulsa Intro para coser"
        }
        "Other side" => "Otro lado",
        "Outline of" => "Contorno de",
        "Outline offsets and clean-up" => "Desplazamientos del contorno y limpieza",
        "Over" => "Encima",
        "Overlap the pieces on the 2D board. A supplies fabric and placement." => {
            "Superponer las piezas en el tablero 2D. A aporta la tela y la colocación."
        }
        "Overlapping within" => "Superpuestos a menos de",
        "Overlays" => "Superposiciones",
        "Own collision distance" => "Distancia de colisión propia",
        "Own friction" => "Rozamiento propio",
        "Coulomb friction coefficient of this fabric on the avatar, the floor and other cloth; two fabrics rub with the mean of theirs. Off: the scene's Friction in Simulation" => {
            "Coeficiente de rozamiento de Coulomb de este tejido sobre el avatar, el suelo y otra tela; dos tejidos rozan con la media de los suyos. Desactivada: el rozamiento de la escena en Simulación"
        }
        "Without its own friction a fabric uses the scene's, in Simulation." => {
            "Sin rozamiento propio, un tejido usa el de la escena, en Simulación."
        }
        "PATTERN DISPLAY" => "VISUALIZACIÓN DEL PATRÓN",
        "Pack every piece into the unit square of texture space; fabric textures are left out" => {
            "Empaquetar todas las piezas en el cuadrado unidad del espacio de textura; las texturas de tela se omiten"
        }
        "Paint visible cloth · Shift erases · right drag orbits · simulation paused" => {
            "Pinta la tela visible · Shift borra · arrastrar con el botón derecho orbita · simulación en pausa"
        }
        "Parallel copies of this segment inside the piece" => {
            "Copias paralelas de este segmento dentro de la pieza"
        }
        "Pattern outlines: generic ASCII DXF · physical SVG subsets" => {
            "Contornos de patrón: DXF ASCII genérico · subconjuntos SVG físicos"
        }
        "Pause and mark faces around up to 12 strongest detected vertices. Export report includes motion measurements." => {
            "Pausar y marcar caras alrededor de los 12 vértices detectados más fuertes. El informe exportado incluye medidas de movimiento."
        }
        "Pick a segment on another piece…" => "Elige un segmento de otra pieza…",
        "Pick the other segment…" => "Elige el otro segmento…",
        "Piece names" => "Nombres de las piezas",
        "Pieces stay split along seams." => "Las piezas siguen separadas en las costuras.",
        "Pieces share their vertices along welded seams." => {
            "Las piezas comparten sus vértices en las costuras soldadas."
        }
        "Pin" => "Alfiler",
        "Place" => "Colocar",
        "Position" => "Posición",
        "Position in the piece, from its top-left corner" => {
            "Posición en la pieza, desde su esquina superior izquierda"
        }
        "Preset" => "Preajuste",
        "Preview" => "Vista previa",
        "Print a PNG image on this piece, 12 cm wide at its middle" => {
            "Estampar una imagen PNG en esta pieza, de 12 cm de ancho en su centro"
        }
        "Print on the back face of the fabric instead" => "Estampar en la cara trasera de la tela",
        "Project and template JSON · garment OBJ · SVG patterns · fiber guides" => {
            "Proyecto y plantilla JSON · OBJ de la prenda · patrones SVG · guías del hilo"
        }
        "Project and template JSON · garment OBJ (welded, quads, retopology, baked look) · glTF · GLB · FBX · USD · USDZ · Alembic · MDD and PC2 caches · SVG patterns · fiber guides" => {
            "Proyecto y plantilla JSON · OBJ de la prenda (soldado, cuadriláteros, retopología, aspecto horneado) · glTF · GLB · FBX · USD · USDZ · Alembic · cachés MDD y PC2 · patrones SVG · guías del hilo"
        }
        "Industrial DXF and PDF are not yet supported." => {
            "El DXF industrial y el PDF aún no se admiten."
        }
        "Put the first shape in the middle of the piece" => {
            "Poner la primera forma en el centro de la pieza"
        }
        "Quality" => "Calidad",
        "Quick actions · Q" => "Acciones rápidas · Q",
        "Quick · Q" => "Rápido · Q",
        "RULERS & GUIDES" => "REGLAS Y GUÍAS",
        "Ratio" => "Proporción",
        "Real width the image spans; set it from a known measurement to trace at scale" => {
            "Ancho real que abarca la imagen; ajústalo con una medida conocida para calcar a escala"
        }
        "Refresh" => "Actualizar",
        "Remesh" => "Rehacer malla",
        "Remove" => "Quitar",
        "Remove seams, pins, internal lines and target lengths first." => {
            "Quita antes costuras, alfileres, líneas internas y largos objetivo."
        }
        "Remove tacks" => "Quitar hilvanes",
        "Remove the cloth inside this closed shape" => {
            "Quitar la tela dentro de esta forma cerrada"
        }
        "Remove this point and rejoin its two boundaries (Del)" => {
            "Quitar este punto y unir sus dos bordes (Supr)"
        }
        "Remove this segment from the draft" => "Quitar este segmento del trazo",
        "Repeated reversals, not rendering FPS. Real fabric vibration can also trigger this indicator." => {
            "Inversiones repetidas, no FPS de dibujo. La vibración real de la tela también puede activar este indicador."
        }
        "Replace both incident curves by straight boundaries" => {
            "Reemplazar las dos curvas que llegan por bordes rectos"
        }
        "Replace the garment with this T-shirt" => "Reemplazar la prenda por esta camiseta",
        "Replace…" => "Reemplazar…",
        "Replicate" => "Repetir",
        "Reset" => "Restablecer",
        "Reset 3D arrangement" => "Restablecer la colocación 3D",
        "Reset all layers" => "Restablecer todas las capas",
        "Reshape the avatar to these measurements, then confirm it like an imported avatar" => {
            "Remodelar el avatar a estas medidas y confirmarlo como un avatar importado"
        }
        "Rest" => "Reposo",
        "Rest length of every outline segment, in millimetres; off, only the selected piece shows them" => {
            "Largo en reposo de cada segmento del contorno, en milímetros; desactivado, solo la pieza seleccionada los muestra"
        }
        "Seam chips" => "Chips de costura",
        "A numbered chip in each seam's colour beside its sewn edges, the same number on both sides" => {
            "Un chip numerado del color de cada costura junto a sus bordes cosidos, con el mismo número en ambos lados"
        }
        "Seam guide lines" => "Líneas guía de costura",
        "On fold" => "Al doblez",
        "Fold edge missing" => "Falta el borde de doblez",
        "Start a pattern" => "Empieza un patrón",
        "Print tiles 1:1" => "Mosaico de impresión 1:1",
        "The pages the pieces print on at actual size, as arranged on the board: page names, margins, registration marks and a 100 mm test square. The saved PDF lays the pieces out on its own sheet." => {
            "Las hojas en las que se imprimen las piezas a tamaño real, tal como están en el tablero: nombres de hoja, márgenes, marcas de registro y un cuadro de prueba de 100 mm. El PDF guardado coloca las piezas en su propio pliego."
        }
        "Portrait" => "Vertical",
        "Landscape" => "Horizontal",
        "portrait" => "vertical",
        "landscape" => "horizontal",
        "15° steps" => "pasos de 15°",
        "no snapping" => "sin imán",
        "last point" => "último punto",
        "close" => "cerrar",
        "finish" => "terminar",
        "cancel" => "cancelar",
        "nudge 1 mm" => "mover 1 mm",
        "delete point" => "borrar punto",
        "Pen: click for corners, drag for curves" => {
            "Pluma: clic para esquinas, arrastrar para curvas"
        }
        "Or File › Import › DXF or SVG patterns" => "O Archivo › Importar › Patrones DXF o SVG",
        "Dashed lines between the sewn sides of every seam; the chosen or hovered seam always shows them" => {
            "Líneas discontinuas entre los lados cosidos de cada costura; la costura elegida o bajo el puntero siempre las muestra"
        }
        "Restore" => "Restaurar",
        "Reverse" => "Invertir",
        "Reverse side B · F or Shift + wheel over either canvas" => {
            "Invertir el lado B · F o Shift + rueda sobre cualquier lienzo"
        }
        "Reverse the entire B side" => "Invertir todo el lado B",
        "Right-click either canvas to choose a tool" => {
            "Clic derecho en cualquier lienzo para elegir herramienta"
        }
        "Rotate" => "Rotar",
        "Rotate (R)" => "Rotar (R)",
        "Rotate and scale the selected points about their centre" => {
            "Rotar y escalar los puntos seleccionados alrededor de su centro"
        }
        "Rotation" => "Rotación",
        "Round this corner" => "Redondear esta esquina",
        "Ruffle width" => "Ancho del volante",
        "Rulers" => "Reglas",
        "Run each copy up to the outline instead of stopping at the segment's ends" => {
            "Llevar cada copia hasta el contorno en vez de pararla en los extremos del segmento"
        }
        "Run simulation to measure motion." => "Simula para medir el movimiento.",
        "SELECTED SEAM" => "COSTURA SELECCIONADA",
        "Same scale both ways" => "Misma escala en ambos sentidos",
        "Save board as PNG…" => "Guardar el tablero como PNG…",
        "Save current view" => "Guardar la vista actual",
        "Save the 2D board exactly as shown, at screen resolution" => {
            "Guardar el tablero 2D tal como se ve, a la resolución de pantalla"
        }
        "Saved views" => "Vistas guardadas",
        "Scale" => "Escala",
        "Scale piece" => "Escalar pieza",
        "Scale the piece, its holes and internal lines about its centre" => {
            "Escalar la pieza, sus agujeros y sus líneas internas alrededor de su centro"
        }
        "Scene and props" => "Escena y objetos",
        "Seam links" => "Enlaces de costura",
        "Segment" => "Segmento",
        "Segment lengths" => "Largos de los segmentos",
        "Select A then B in either view. Ranges use rest length, in mm." => {
            "Elige A y luego B en cualquier vista. Los tramos usan el largo en reposo, en mm."
        }
        "Select a piece in the list or in a view. Pen / Rectangle to draw; Sew to assemble." => {
            "Elige una pieza en la lista o en una vista. Pluma / Rectángulo para dibujar; Coser para montar."
        }
        "Select a piece to edit its fabric." => "Elige una pieza para editar su tela.",
        "Set exact length" => "Fijar largo exacto",
        "Sewing at cursor" => "Costura bajo el cursor",
        "Sewing audit" => "Revisión de costuras",
        "Sewn boundaries and those with targets, allowances or notches keep their points." => {
            "Los bordes cosidos y los que tienen objetivos, márgenes o piquetes conservan sus puntos."
        }
        "Shapes created in one go, the first one included" => {
            "Formas creadas de una vez, la primera incluida"
        }
        "Shapes, mirrors and booleans near the cursor" => {
            "Formas, reflejos y booleanas cerca del cursor"
        }
        "Shift-click two pieces. The active piece is A." => {
            "Shift+clic en dos piezas. La pieza activa es A."
        }
        "Show only the pieces selected now; press again to show every piece" => {
            "Mostrar solo las piezas seleccionadas ahora; vuelve a pulsar para mostrar todas"
        }
        "Show only the shaded garment and avatar. Keeps your overlay settings for later." => {
            "Mostrar solo la prenda y el avatar sombreados. Guarda tus superposiciones para luego."
        }
        "Show skeleton (X-ray)" => "Mostrar esqueleto (rayos X)",
        "Show the panel on the anchor without changing the document" => {
            "Mostrar la pieza en el ancla sin cambiar el documento"
        }
        "Signed millimetres; typing does not change the pattern" => {
            "Milímetros con signo; escribir no cambia el patrón"
        }
        "Silhouette" => "Silueta",
        "Simulation state" => "Estado de la simulación",
        "Size of the drawn outline" => "Tamaño del contorno dibujado",
        "Size of the supporting ellipse. The sector is closed by two radii." => {
            "Tamaño de la elipse de apoyo. El sector se cierra con dos radios."
        }
        "Size on screen. Zero uses the original point grab. The brush follows the picked piece's surface, avoiding nearby disconnected layers." => {
            "Tamaño en pantalla. Cero usa el agarre de punto original. El pincel sigue la superficie de la pieza elegida y evita capas cercanas que no están unidas."
        }
        "Smooth tangents" => "Tangentes suaves",
        "Solver settings" => "Ajustes del solver",
        "Split" => "Dividir",
        "Split at point" => "Dividir en un punto",
        "Static avatars: OBJ · glTF · GLB · VRM · STL · PLY · COLLADA · FBX" => {
            "Avatares estáticos: OBJ · glTF · GLB · VRM · STL · PLY · COLLADA · FBX"
        }
        "Store this required length and set the boundary to it" => {
            "Guardar este largo exigido y llevar el borde a él"
        }
        "Strain map · Alt+7" => "Mapa de deformación · Alt+7",
        "Strain that reaches the last of the eight colours" => {
            "Deformación que alcanza el último de los ocho colores"
        }
        "Strength" => "Fuerza",
        "Stretch under 5 N on a 5 cm strip" => "Estiramiento bajo 5 N en una tira de 5 cm",
        "Superimpose" => "Superponer",
        "Swap A / B" => "Intercambiar A / B",
        "Swap seam ends · F" => "Intercambiar extremos de costura · F",
        "T-shirt from measurements" => "Camiseta por medidas",
        "AI agents" => "Agentes de IA",
        "Let AI agents use FashionCraft" => "Dejar que los agentes de IA usen FashionCraft",
        "MCP clients such as Claude Desktop, Claude Code, Cursor or ArtCraft's gateway work in this window through fashioncraft-cli mcp. Off, nothing listens." => {
            "Los clientes MCP como Claude Desktop, Claude Code, Cursor o la pasarela de ArtCraft trabajan en esta ventana a través de fashioncraft-cli mcp. Apagado, nada escucha."
        }
        "They work in the open window, with undo, and save and export only into Documents/FashionCraft." => {
            "Trabajan en la ventana abierta, con deshacer, y solo guardan y exportan en Documentos/FashionCraft."
        }
        "MCP client entry" => "Entrada para el cliente MCP",
        "Assistant" => "Asistente",
        "You" => "Tú",
        "Connection" => "Conexión",
        "New chat" => "Nuevo chat",
        "Model" => "Modelo",
        "Address" => "Dirección",
        "API key" => "Clave de API",
        "paste a key to save it" => "pega una clave para guardarla",
        "Save" => "Guardar",
        "Forget it" => "Olvidarla",
        "Using the key in" => "Usando la clave de",
        "No key yet: create one in the provider's console." => {
            "Aún no hay clave: crea una en la consola del proveedor."
        }
        "A key is saved in the macOS keychain." => "Hay una clave guardada en el llavero de macOS.",
        "A key is saved in the Windows credential manager." => {
            "Hay una clave guardada en el administrador de credenciales de Windows."
        }
        "A key is saved in a private file in FashionCraft's session folder." => {
            "Hay una clave guardada en un archivo privado de la carpeta de sesión de FashionCraft."
        }
        "Your messages, the scene's summary and screenshots go to this provider. A local model keeps them on this computer." => {
            "Tus mensajes, el resumen de la escena y las capturas van a este proveedor. Un modelo local los deja en este ordenador."
        }
        "Claude Code default" => "Modelo predeterminado de Claude Code",
        "Uses your Claude Code login. Messages and requested screenshots go to Claude." => {
            "Usa tu sesión de Claude Code. Los mensajes y las capturas solicitadas se envían a Claude."
        }
        "Codex default" => "Modelo predeterminado de Codex",
        "Uses the ChatGPT account signed in with codex login. Messages and requested screenshots go to OpenAI." => {
            "Usa la cuenta de ChatGPT conectada con codex login. Los mensajes y las capturas solicitadas se envían a OpenAI."
        }
        "Gemini CLI default" => "Modelo predeterminado de Gemini CLI",
        "Uses your Gemini CLI login. Messages and requested screenshots go to Google." => {
            "Usa tu sesión de Gemini CLI. Los mensajes y las capturas solicitadas se envían a Google."
        }
        "Antigravity default" => "Modelo predeterminado de Antigravity",
        "Uses your Antigravity CLI (agy) login. Messages and requested screenshots go to Google Antigravity." => {
            "Usa tu sesión de Antigravity CLI (agy). Los mensajes y las capturas solicitadas se envían a Google Antigravity."
        }
        "no model chosen" => "ningún modelo elegido",
        "Stopping after this step…" => "Deteniendo tras este paso…",
        "Thinking…" => "Pensando…",
        "Send" => "Enviar",
        "The assistant stopped unexpectedly." => "El asistente se detuvo de forma inesperada.",
        "Reading the scene" => "Leyendo la escena",
        "Looking up commands" => "Buscando comandos",
        "Running a command" => "Ejecutando un comando",
        "Drafting a pattern" => "Trazando un patrón",
        "Changing the fabric" => "Cambiando la tela",
        "Changing the colour" => "Cambiando el color",
        "Looking at the 3D view" => "Mirando la vista 3D",
        "Saving the project" => "Guardando el proyecto",
        "Exporting the garment" => "Exportando la prenda",
        "Using a tool" => "Usando una herramienta",
        "Opening an attached file" => "Abriendo un archivo adjunto",
        "Look at the attached files." => "Mira los archivos adjuntos.",
        "Drop the files here to attach them" => "Suelta aquí los archivos para adjuntarlos",
        "Pictures, PDFs, text, CSV tables and DXF or SVG patterns. You can also drop files here or paste a picture with Cmd+V." => {
            "Imágenes, PDF, texto, tablas CSV y patrones DXF o SVG. También puedes soltar archivos aquí o pegar una imagen con Cmd+V."
        }
        "Attach files" => "Adjuntar archivos",
        "Pictures, documents, tables and patterns" => "Imágenes, documentos, tablas y patrones",
        "All files" => "Todos los archivos",
        "Continue" => "Continuar",
        "Continue." => "Continúa.",
        "Go on from where it paused, with everything so far" => {
            "Seguir desde donde se pausó, con todo lo hecho hasta ahora"
        }
        "Review" => "Revisión",
        "Pause every" => "Pausar cada",
        "Stop after this many steps so you can look before it goes on (off: it works until the job is done)" => {
            "Parar tras estos pasos para que mires antes de seguir (apagado: trabaja hasta terminar)"
        }
        "in" => "entrada",
        "out" => "salida",
        "cached" => "en caché",
        "This conversation's tokens, as the provider reported them: new input, output and input read from its cache. Money is estimated from published prices, where they are known (≈)." => {
            "Tokens de esta conversación según el proveedor: entrada nueva, salida y entrada leída de su caché. El dinero se estima con los precios publicados, donde se conocen (≈)."
        }
        "of the usage limit used, as the provider reports it" => {
            "del límite de uso consumido, según el proveedor"
        }
        "Context:" => "Contexto:",
        "how full the model's context window is; not the plan's limit, which this provider does not report" => {
            "cuánto ocupa la ventana de contexto del modelo; no es el límite del plan, que este proveedor no informa"
        }
        "Copy conversation" => "Copiar la conversación",
        "Conversation copied" => "Conversación copiada",
        "Reading a piece" => "Leyendo una pieza",
        "Selecting" => "Seleccionando",
        "Creating a piece" => "Creando una pieza",
        "Moving points" => "Moviendo puntos",
        "Setting a length" => "Ajustando una longitud",
        "Adding a point" => "Añadiendo un punto",
        "Adding a dart" => "Añadiendo una pinza",
        "Adding pleats" => "Añadiendo pliegues",
        "Editing a piece" => "Editando una pieza",
        "Sewing segments" => "Cosiendo segmentos",
        "Editing a seam" => "Editando una costura",
        "Placing a piece on the body" => "Colocando una pieza en el cuerpo",
        "Setting fabric parameters" => "Ajustando los parámetros de la tela",
        "Changing the avatar" => "Cambiando el avatar",
        "Posing the avatar" => "Posando el avatar",
        "Grading sizes" => "Escalando tallas",
        "Reading the size chart" => "Leyendo la tabla de tallas",
        "Rendering" => "Renderizando",
        "The Assistant (Window › Assistant) works in this window with Claude, ChatGPT, Gemini or a local model; set its connection in its own window." => {
            "El Asistente (Ventana › Asistente) trabaja en esta ventana con Claude, ChatGPT, Gemini o un modelo local; su conexión se configura en su propia ventana."
        }
        "Tack" => "Hilván",
        "Target" => "Objetivo",
        "Technical view · Alt+0" => "Vista técnica · Alt+0",
        "The highlighted edge is side A. The next edge becomes side B." => {
            "El borde resaltado es el lado A. El siguiente borde será el lado B."
        }
        "The larger the %, the more the fabric stretches. This is not the strain at failure." => {
            "Cuanto mayor el %, más se estira la tela. No es la deformación de rotura."
        }
        "Thick" => "Gruesa",
        "This avatar ships no arrangement anchors (arrangement.json next to its OBJ), and its shape does not allow estimating them: it should stand Y up, facing +Z, arms away from the body." => {
            "Este avatar no trae anclas de colocación (arrangement.json junto a su OBJ) y su forma no permite estimarlas: debe estar de pie con Y arriba, mirando a +Z y con los brazos separados del cuerpo."
        }
        "To" => "Hasta",
        "Topstitching and zippers go along a selected segment." => {
            "El pespunte y las cremalleras van a lo largo de un segmento seleccionado."
        }
        "Trace over a scanned or photographed pattern (PNG or TIFF)" => {
            "Calcar sobre un patrón escaneado o fotografiado (PNG o TIFF)"
        }
        "Transform" => "Transformar",
        "Turn" => "Giro",
        "Turn the image around its centre to square a skewed scan" => {
            "Girar la imagen alrededor de su centro para enderezar un escaneo torcido"
        }
        "Uncommitted drawing and sewing previews are not included in the report." => {
            "Los trazos y las costuras sin confirmar no se incluyen en el informe."
        }
        "Under" => "Debajo",
        "Unfasten" => "Desabrochar",
        "Unfold across this segment" => "Desplegar a través de este segmento",
        "Ungroup" => "Desagrupar",
        "Unified UV" => "UV unificadas",
        "Uniform" => "Uniforme",
        "Units" => "Unidades",
        "Unlink mirror" => "Desenlazar reflejo",
        "Unlock all" => "Desbloquear todo",
        "Up" => "Arriba",
        "Up to outline" => "Hasta el contorno",
        "Use the current average gap, left to right: equal gaps within the same overall width" => {
            "Usar la separación media actual, de izquierda a derecha: separaciones iguales dentro del mismo ancho total"
        }
        "Vertical field of view; also sets the orthographic view's size" => {
            "Campo de visión vertical; también fija el tamaño de la vista ortográfica"
        }
        "Vertical scale" => "Escala vertical",
        "Where the wind comes from: 0° is +Z, 90° is +X, seen from above" => {
            "De dónde viene el viento: 0° es +Z, 90° es +X, visto desde arriba"
        }
        "Width" => "Ancho",
        "Wind" => "Viento",
        "Wind speed" => "Velocidad del viento",
        "Wireframe" => "Malla de alambre",
        "Without its own collision distance a fabric uses the scene's, in Simulation." => {
            "Sin distancia de colisión propia, una tela usa la de la escena, en Simulación."
        }
        "Wrap around body" => "Envolver alrededor del cuerpo",
        "X: left / right · Y: up / down in local pattern coordinates." => {
            "X: izquierda / derecha · Y: arriba / abajo en coordenadas locales del patrón."
        }
        "Z up" => "Z arriba",
        "angle" => "ángulo",
        "every" => "cada",
        "from skin" => "desde la piel",
        "|stretch − 1| against the same range for every fabric" => {
            "|estiramiento − 1| con el mismo rango para todas las telas"
        }
        // Status messages, hints and tabs.
        "180° is flat; less folds toward the piece's front, more away from it" => {
            "180° es plano; menos dobla hacia el derecho de la pieza, más la aleja de él"
        }
        "A diamond hole of this width and height at Centre, its upper and lower legs sewn together: it closes into a dart along the height" => {
            "Un hueco en rombo de este ancho y alto en el centro, con sus lados superior e inferior cosidos: se cierra en una pinza a lo alto"
        }
        "A flat sketch: plain garment colour with outline and silhouette lines" => {
            "Un boceto plano: color liso de la prenda con contorno y líneas de silueta"
        }
        "A steady breeze. Cloth feels pressure drag where it faces the flow, and the same drag slows it as it falls" => {
            "Una brisa constante. La tela nota el arrastre donde da al flujo, y ese mismo arrastre la frena al caer"
        }
        "Add Bézier handles" => "Añadir tiradores Bézier",
        "Anchor" => "Anclaje",
        "Animation deleted" => "Animación borrada",
        "Anisotropy" => "Anisotropía",
        "Appearance fixture has not been saved" => "La muestra de apariencia no se ha guardado",
        "Apply seam" => "Aplicar costura",
        "Archived" => "Archivado",
        "Board capture failed: the board is not on screen" => {
            "No se pudo capturar el tablero: no está en pantalla"
        }
        "Bone" => "Hueso",
        "Both ends move by the same amount" => "Ambos extremos se mueven lo mismo",
        "Brush px" => "Pincel px",
        "Bust, hip, shoulders, length and placement from the current avatar" => {
            "Busto, cadera, hombros, largo y colocación del avatar actual"
        }
        "Capturing the 3D view…" => "Capturando la vista 3D…",
        "Carry this end on straight up to the outline or the nearest line" => {
            "Prolonga este extremo en línea recta hasta el contorno o la línea más cercana"
        }
        "Choose boundaries in either view · F: flip · E: ease" => {
            "Elige bordes en cualquier vista · F: invertir · E: embeber"
        }
        "Choose two boundaries in 2D or 3D, then create the seam in Properties" => {
            "Elige dos bordes en 2D o 3D y crea la costura en Propiedades"
        }
        "Choose two different positions on the boundary" => {
            "Elige dos posiciones distintas del borde"
        }
        "Choose, then drag on the 2D board. Shift makes a circle or square." => {
            "Elige y arrastra en el tablero 2D. Mayús hace un círculo o un cuadrado."
        }
        "Click a boundary to choose its panel, then draw inside · Enter: finish" => {
            "Haz clic en un borde para elegir su pieza y dibuja dentro · Intro: terminar"
        }
        "Click a second segment: the one that differs takes the other's length, moving the end chosen above" => {
            "Haz clic en un segundo segmento: el que difiere toma la longitud del otro, moviendo el extremo elegido arriba"
        }
        "Click another internal line of this piece; grouped lines move together" => {
            "Haz clic en otra línea interna de esta pieza; las líneas agrupadas se mueven juntas"
        }
        "Click on the cloth to pin it" => "Haz clic en la tela para fijarla con un alfiler",
        "Click on the cloth to tack it" => "Haz clic en la tela para hilvanarla",
        "Click the cloth to pin a point where it is · drag a box to pin an area · click a pin to remove it · Cmd+drag removes the pins in a box" => {
            "Haz clic en la tela para fijar un punto donde está · arrastra un recuadro para fijar una zona · haz clic en un alfiler para quitarlo · Cmd+arrastrar quita los alfileres de un recuadro"
        }
        "Click two points of the cloth to hold them together, like a basting stitch" => {
            "Haz clic en dos puntos de la tela para unirlos, como un hilván"
        }
        "Close contour" => "Cerrar contorno",
        "Commit or cancel the multi-edge seam before simulating" => {
            "Confirma o cancela la costura de varios bordes antes de simular"
        }
        "Commit the seam" => "Confirmar la costura",
        "Convert to straight segment" => "Convertir en segmento recto",
        "Coulomb friction coefficient of every contact: cloth on the avatar, on itself and on the floor. 0 lets cloth slide freely. A fabric can set its own in the Fabric tab" => {
            "Coeficiente de rozamiento de Coulomb de todo contacto: tela sobre el avatar, sobre sí misma y sobre el suelo. 0 deja que la tela resbale libremente. Un tejido puede fijar el suyo en la pestaña Tejido"
        }
        "Crease the piece along this line at a set angle, like a pressed pleat" => {
            "Marca un pliegue en la pieza a lo largo de esta línea con un ángulo dado, como una tabla planchada"
        }
        "Create or cancel the freehand panel before simulating" => {
            "Crea o cancela la pieza a mano alzada antes de simular"
        }
        "Cut in two and sewn along the cut" => "Cortada en dos y cosida por el corte",
        "A hole lies across the cut; move the cut line" => {
            "Un agujero queda sobre el corte; mueve la línea de corte"
        }
        "Delete the seams on the outline and on the shape first" => {
            "Borra antes las costuras del contorno y de la forma"
        }
        "Clear the elastic, tape or folds on the outline and on the shape first" => {
            "Quita antes el elástico, la cinta o los pliegues del contorno y de la forma"
        }
        "Only a closed internal shape can become the outline" => {
            "Solo una forma interna cerrada puede ser el contorno"
        }
        "A hole lies outside the new outline; delete it first" => {
            "Un agujero queda fuera del contorno nuevo; bórralo antes"
        }
        "Remove the pins that are not on the new outline's corners first" => {
            "Quita antes los alfileres que no están en las esquinas del contorno nuevo"
        }
        "Release pins, unfreeze and activate the piece before replacing its outline" => {
            "Suelta los alfileres, descongela y activa la pieza antes de reemplazar su contorno"
        }
        "Unlink the mirrored pair before replacing the outline" => {
            "Separa la pareja enlazada antes de reemplazar el contorno"
        }
        "Replacing the outline needs an editable contour" => {
            "Reemplazar el contorno requiere un contorno editable"
        }
        "Outline replaced by the shape" => "Contorno reemplazado por la forma",
        "Wedge opened along the line" => "Cuña abierta por la línea",
        "Recording · moving into the first pose…" => "Grabando · yendo a la primera pose…",
        "A line with one segment is deleted, not trimmed" => {
            "Una línea de un solo tramo se borra, no se recorta"
        }
        "Pick one of the line's segments" => "Elige uno de los tramos de la línea",
        "Pick one of the shape's segments" => "Elige uno de los tramos de la forma",
        "Open the wedge by 0.1° to 90°" => "Abre la cuña entre 0,1° y 90°",
        "DXF panels added · move and sew them in the workspace · Undo is available" => {
            "Piezas DXF añadidas · muévelas y cóselas en el espacio de trabajo · se puede deshacer"
        }
        "Damping" => "Amortiguación",
        "Diamond dart added and sewn" => "Pinza en rombo añadida y cosida",
        "Distances to the outline from the cursor while drawing an internal line, and from the selected internal line" => {
            "Distancias al contorno desde el cursor al dibujar una línea interna, y desde la línea interna seleccionada"
        }
        "Drag a graphic to move it · its corners scale it · its top handle turns it (Shift: 15°) · Delete removes it" => {
            "Arrastra un gráfico para moverlo · sus esquinas lo escalan · su tirador superior lo gira (Mayús: 15°) · Supr lo quita"
        }
        "Drag points to edit · Shift+click to add · drag empty space to box select · Ctrl+C / Ctrl+V" => {
            "Arrastra puntos para editar · Mayús+clic para añadir · arrastra en vacío para seleccionar con recuadro · Ctrl+C / Ctrl+V"
        }
        "Estimated tension against each fabric's limit: stiff fabrics reach it sooner" => {
            "Tensión estimada frente al límite de cada tejido: los tejidos rígidos lo alcanzan antes"
        }
        "Existing seams" => "Costuras existentes",
        "Export OBJ" => "Exportar OBJ",
        "Export OBJ (selected)" => "Exportar OBJ (selección)",
        "Eyedropper cancelled" => "Cuentagotas cancelado",
        "Eyedropper: no cloth there" => "Cuentagotas: ahí no hay tela",
        "Fabric appearance is unchanged" => "La apariencia del tejido no cambia",
        "Finish line" => "Terminar línea",
        "Finish or cancel the current drawing, placement or sewing before importing patterns" => {
            "Termina o cancela el dibujo, la colocación o la costura en curso antes de importar patrones"
        }
        "First point chosen · click the point to tack it to" => {
            "Primer punto elegido · haz clic en el punto al que hilvanarlo"
        }
        "Flip" => "Invertir",
        "Flipped" => "Invertida",
        "Fold angle" => "Ángulo de pliegue",
        "A zipper along this seam: only the share its slider has closed is sewn" => {
            "Una cremallera a lo largo de esta costura: solo se cose el tramo que ha cerrado el cursor"
        }
        "How far the slider has closed it, from the seam's start: 0 % open and apart, 100 % closed" => {
            "Cuánto la ha cerrado el cursor desde el inicio de la costura: 0 % abierta y separada, 100 % cerrada"
        }
        "Tape width" => "Ancho de la cinta",
        "A zipper needs a closed share of 0 to 100 % and a width of 2 to 50 mm" => {
            "Una cremallera necesita un cierre de 0 a 100 % y un ancho de 2 a 50 mm"
        }
        "Free both boundaries without deleting the fabric. Shortcut: Del. Undo: Ctrl+Z." => {
            "Libera ambos bordes sin borrar el tejido. Atajo: Supr. Deshacer: Ctrl+Z."
        }
        "Front view of the avatar behind the pieces, lined up with the first piece that faces the front" => {
            "Vista frontal del avatar detrás de las piezas, alineada con la primera pieza que mira al frente"
        }
        "Gap the simulator keeps between this fabric and the avatar, the floor or other cloth; two fabrics keep the mean of theirs. Off: the scene's Collision distance in Simulation" => {
            "Separación que el simulador mantiene entre este tejido y el avatar, el suelo u otra tela; dos tejidos mantienen la media de las suyas. Desactivada: la distancia de colisión de la escena en Simulación"
        }
        "Gap the solver keeps between cloth and the avatar, the floor and other cloth. Larger is more forgiving with thick layers; smaller fits closer. A fabric can set its own in the Fabric tab; two sides keep the mean" => {
            "Separación que el simulador mantiene entre la tela y el avatar, el suelo y otra tela. Más grande tolera mejor las capas gruesas; más pequeña ajusta más. Un tejido puede fijar la suya en la pestaña Tejido; dos caras mantienen la media"
        }
        "Guide deleted" => "Guía borrada",
        "Guide limit reached; delete some guides first" => {
            "Límite de guías alcanzado; borra algunas antes"
        }
        "Hole cut · fill it back in from the piece inspector" => {
            "Hueco recortado · vuelve a rellenarlo desde el inspector de la pieza"
        }
        "Hole filled · an internal shape keeps its outline" => {
            "Hueco rellenado · una forma interna conserva su contorno"
        }
        "How solid the print looks; the image's own transparency adds to it" => {
            "Cuán opaco se ve el estampado; la transparencia propia de la imagen se suma"
        }
        "In the new pose · the drape followed the body" => {
            "En la nueva pose · el drapeado siguió al cuerpo"
        }
        "Internal shape added · select it to cut it out as a hole" => {
            "Forma interna añadida · selecciónala para recortarla como hueco"
        }
        "Isolation ended: every piece is shown again" => {
            "Aislamiento terminado: se vuelven a mostrar todas las piezas"
        }
        "Iterations" => "Iteraciones",
        "Join the pieces this seam sews edge to edge into one piece; the seam goes away" => {
            "Une en una sola pieza las piezas que esta costura cose borde con borde; la costura desaparece"
        }
        "Lay the selected pieces flat on their arrangement again; the rest keeps its drape" => {
            "Vuelve a extender las piezas seleccionadas en su colocación; el resto conserva su drapeado"
        }
        "Length ×" => "Longitud ×",
        "Limb placed · Move into pose to bring the avatar there" => {
            "Miembro colocado · Mover a la pose para llevar allí el avatar"
        }
        "Mark issue · D" => "Marcar problema · D",
        "Material coordinates in millimetres; the rest origin is re-based without moving the other points" => {
            "Coordenadas del material en milímetros; el origen de reposo se recoloca sin mover los demás puntos"
        }
        "Mesh axis" => "Eje de la malla",
        "Mirror the piece across this straight segment into the whole piece; the segment ends up inside it" => {
            "Refleja la pieza sobre este segmento recto para obtener la pieza entera; el segmento queda dentro"
        }
        "Move the avatar into this pose while simulating: the drape follows the body" => {
            "Lleva el avatar a esta pose mientras simula: el drapeado sigue al cuerpo"
        }
        "New project · one unsewn rectangle" => "Proyecto nuevo · un rectángulo sin coser",
        "No visible cloth inside the box" => "No hay tela visible dentro del recuadro",
        "Number keys: 2 front · 8 back · 4/6 avatar's right/left side · 5 top · 0 bottom · 1/3 three-quarter right/left · F frame" => {
            "Teclas numéricas: 2 frente · 8 espalda · 4/6 lado derecho/izquierdo del avatar · 5 arriba · 0 abajo · 1/3 tres cuartos derecha/izquierda · F encuadrar"
        }
        "Only lines of the same piece can be grouped" => {
            "Solo se pueden agrupar líneas de la misma pieza"
        }
        "Outline copied as an internal shape" => "Contorno copiado como forma interna",
        "Panel holds already match the request" => {
            "Las sujeciones de las piezas ya coinciden con lo pedido"
        }
        "Panel holds updated" => "Sujeciones de las piezas actualizadas",
        "Partial sewing · click the other endpoint on this boundary" => {
            "Costura parcial · haz clic en el otro extremo de este borde"
        }
        "Pause and paint problem faces in 3D" => "Pausa y pinta las caras con problemas en 3D",
        "Pen: click = corner · drag = curve · click the first corner to close" => {
            "Pluma: clic = esquina · arrastrar = curva · clic en la primera esquina para cerrar"
        }
        "Pick partial range (two clicks)" => "Elegir tramo parcial (dos clics)",
        "Pick two different points" => "Elige dos puntos distintos",
        "Pieces arranged · Ctrl+Z undoes it" => "Piezas colocadas · Ctrl+Z lo deshace",
        "Pieces merged along the seam" => "Piezas unidas por la costura",
        "Points arranged · Ctrl+Z undoes it" => "Puntos colocados · Ctrl+Z lo deshace",
        "Pose applied · the drape starts again from the arrangement" => {
            "Pose aplicada · el drapeado vuelve a empezar desde la colocación"
        }
        "Pressure" => "Presión",
        "Pushes the piece along its normal, like air inside a closed garment or a cushion; negative values pull. A few pascals already outweigh the fabric" => {
            "Empuja la pieza según su normal, como el aire dentro de una prenda cerrada o un cojín; los valores negativos tiran. Unos pocos pascales ya pesan más que el tejido"
        }
        "Radius (px)" => "Radio (px)",
        "Rebuild the avatar in this pose at once; the drape starts again" => {
            "Reconstruye el avatar en esta pose de inmediato; el drapeado vuelve a empezar"
        }
        "Rebuild the obstacle with these objects; the drape starts again" => {
            "Reconstruye el obstáculo con estos objetos; el drapeado vuelve a empezar"
        }
        "Recording…" => "Grabando…",
        "Rectangle: drag between two opposite corners" => {
            "Rectángulo: arrastra entre dos esquinas opuestas"
        }
        "Redo · Ctrl+Shift+Z" => "Rehacer · Ctrl+Mayús+Z",
        "Reflect in local pattern coordinates; one undoable edit" => {
            "Refleja en coordenadas locales del patrón; una sola edición que se puede deshacer"
        }
        "Release the pins of that piece before superimposing it" => {
            "Quita los alfileres de esa pieza antes de superponerla"
        }
        "Remove extra segments before switching to single-edge sewing" => {
            "Quita los segmentos de más antes de pasar a costura de un solo borde"
        }
        "Right-click for tools · middle-drag to pan · wheel to zoom" => {
            "Clic derecho para herramientas · arrastre central para desplazar · rueda para ampliar"
        }
        "Right-click for tools · two-finger scroll to pan · pinch or Cmd/Ctrl+scroll to zoom" => {
            "Clic derecho para herramientas · dos dedos para desplazar · pellizco o Cmd/Ctrl+rueda para ampliar"
        }
        "Ruler origin moved · double-click the corner to reset it" => {
            "Origen de la regla movido · doble clic en la esquina para restablecerlo"
        }
        "Ruler origin reset" => "Origen de la regla restablecido",
        "SVG panels added · move and sew them in the workspace · Undo is available" => {
            "Piezas SVG añadidas · muévelas y cóselas en el espacio de trabajo · se puede deshacer"
        }
        "Scene updated · the drape starts again from the arrangement" => {
            "Escena actualizada · el drapeado vuelve a empezar desde la colocación"
        }
        "Seam created · pick two more edges, or press Space to simulate" => {
            "Costura creada · elige dos bordes más o pulsa Espacio para simular"
        }
        "Seam removed · drape preserved · Ctrl+Z to undo" => {
            "Costura quitada · drapeado conservado · Ctrl+Z para deshacer"
        }
        "Select a piece to put the image on" => "Selecciona una pieza donde poner la imagen",
        "Select a straight contour segment first" => {
            "Selecciona antes un segmento recto del contorno"
        }
        "Select a straight internal line first" => "Selecciona antes una línea interna recta",
        "Select a closed internal shape first" => "Selecciona antes una forma interna cerrada",
        "Select the pieces first" => "Selecciona antes las piezas",
        "Select the pieces to reset" => "Selecciona las piezas que restablecer",
        "Selected pieces can no longer be picked or box-selected on the board" => {
            "Las piezas seleccionadas ya no se pueden elegir ni seleccionar con recuadro en el tablero"
        }
        "Sew" => "Coser",
        "Shape cloned as a piece of the same fabric" => "Forma clonada como pieza del mismo tejido",
        "Share of the curve points kept; the start value keeps this piece within 0.5 mm" => {
            "Proporción de puntos de curva que se conservan; el valor inicial mantiene esta pieza dentro de 0,5 mm"
        }
        "Simulation layer. Where pieces of different layers touch, only the higher (outer) one gives way, so it settles over the lower one. 0: no layer. Reset to 0 once the garment has settled" => {
            "Capa de simulación. Donde se tocan piezas de capas distintas, solo cede la más alta (exterior), que se asienta sobre la más baja. 0: sin capa. Vuelve a 0 cuando la prenda se haya asentado"
        }
        "Size the piece draws in to along this grain direction, in percent of its cut size, as a fabric that shrinks. 100 % is none" => {
            "Tamaño al que encoge la pieza en esta dirección del hilo, en porcentaje de su tamaño de corte, como un tejido que encoge. 100 % es sin encoger"
        }
        "Space the pieces left to right" => "Espaciar las piezas de izquierda a derecha",
        "Space the pieces top to bottom" => "Espaciar las piezas de arriba abajo",
        "Split the piece in two along this line, carried on to the outline, and sew the halves together; seams crossing the cut are split, not lost" => {
            "Divide la pieza en dos por esta línea, prolongada hasta el contorno, y cose las mitades; las costuras que cruzan el corte se dividen, no se pierden"
        }
        "Start moved to this boundary · click its end" => {
            "Inicio movido a este borde · haz clic en su final"
        }
        "Superimpose works on pieces sewn to another piece" => {
            "Superponer funciona con piezas cosidas a otra pieza"
        }
        "Swap the piece's front and back faces: the fabric's back colour shows on the side that showed its front. Only the look changes" => {
            "Intercambia el derecho y el revés de la pieza: el color del revés del tejido se ve en el lado que mostraba el derecho. Solo cambia el aspecto"
        }
        "T-shirt drafted from the measurements" => "Camiseta trazada a partir de las medidas",
        "Tacked · the two points are drawn together" => "Hilvanado · los dos puntos se juntan",
        "Tacks removed" => "Hilvanes quitados",
        "Target length must be a positive finite value" => {
            "La longitud objetivo debe ser un valor finito positivo"
        }
        "Templates · browse original examples or import a native template" => {
            "Plantillas · explora ejemplos originales o importa una plantilla nativa"
        }
        "Tension at which a fabric counts as stretched to its wearable limit (100 %)" => {
            "Tensión a la que un tejido se considera estirado hasta su límite de uso (100 %)"
        }
        "Texture staged · Apply appearance to show it" => {
            "Textura preparada · Aplicar apariencia para mostrarla"
        }
        "That piece turns and moves so its segment lies along this one, the other way round, as if sewn edge to edge. Start: its start meets this segment's end. End: its end meets this segment's start." => {
            "Esa pieza gira y se mueve para que su segmento quede a lo largo de este, en sentido contrario, como si se cosieran borde con borde. Inicio: su inicio se une al final de este segmento. Final: su final se une al inicio de este segmento."
        }
        "The end point moves; the start stays" => "Se mueve el punto final; el inicio se queda",
        "The start point moves; the end stays" => "Se mueve el punto inicial; el final se queda",
        "The two segments already have the same length" => {
            "Los dos segmentos ya tienen la misma longitud"
        }
        "Trims" => "Avíos",
        "Turn the image on the piece" => "Girar la imagen sobre la pieza",
        "Type the length this boundary must be, then set it exactly" => {
            "Escribe la longitud que debe tener este borde y ajústala con exactitud"
        }
        "Undo · Ctrl+Z" => "Deshacer · Ctrl+Z",
        "Unfolded into the whole piece" => "Desplegada en la pieza entera",
        "Unlock" => "Desbloquear",
        "Uses the two selected pieces' 2D overlap. Failed edits leave the document intact." => {
            "Usa el solape 2D de las dos piezas seleccionadas. Las ediciones fallidas dejan el documento intacto."
        }
        "Wait for the current step to finish, then try again" => {
            "Espera a que termine el paso en curso e inténtalo de nuevo"
        }
        "What goes wrong here? (optional)" => "¿Qué falla aquí? (opcional)",
        "1 · Pick first edge" => "1 · Elegir primer borde",
        "2 · CLICK THE SECOND EDGE" => "2 · HAZ CLIC EN EL SEGUNDO BORDE",
        "2 · Pick second edge" => "2 · Elegir segundo borde",
        "3 · CONFIRM SEAM" => "3 · CONFIRMAR COSTURA",
        "3 · Confirm seam" => "3 · Confirmar costura",
        "A stored target length is invalid and is ignored." => {
            "Una longitud objetivo guardada no es válida y se ignora."
        }
        "Active: simulated and colliding" => "Activa: simulada y con colisión",
        "Add to A" => "Añadir a A",
        "Add to B" => "Añadir a B",
        "Advanced meshing" => "Mallado avanzado",
        "Advanced stiffness" => "Rigidez avanzada",
        "Avatar collision diagnostics" => "Diagnóstico de colisión con el avatar",
        "BUILD THE TWO SEAM SIDES" => "CONSTRUYE LOS DOS LADOS DE LA COSTURA",
        "Bands" => "Bandas",
        "Bust" => "Busto",
        "Camera · standard views, projection and framing" => {
            "Cámara · vistas estándar, proyección y encuadre"
        }
        "Circle / ellipse" => "Círculo / elipse",
        "Click a segment" => "Haz clic en un segmento",
        "Click edges in sewing order. Enter switches A/B. Reverse changes one segment." => {
            "Haz clic en los bordes en orden de costura. Intro cambia A/B. Invertir cambia un segmento."
        }
        "Clockwise" => "Horario",
        "Counterclockwise" => "Antihorario",
        "Dart preview" => "Vista previa de la pinza",
        "Deactivated with its seams: held in place, not sewn, other cloth passes through it" => {
            "Desactivada con sus costuras: sujeta en su sitio, sin coser, otra tela la atraviesa"
        }
        "Deactivated: held in place, other cloth passes through it" => {
            "Desactivada: sujeta en su sitio, otra tela la atraviesa"
        }
        "Delete point (Del)" => "Borrar punto (Supr)",
        "Diagnostics" => "Diagnóstico",
        "Different lengths · click Sew with easing beside the cursor, or press E" => {
            "Longitudes distintas · haz clic en Coser con embebido junto al cursor o pulsa E"
        }
        "Different lengths: easing gathers the longer side. It does not soften the fabric." => {
            "Longitudes distintas: el embebido frunce el lado más largo. No ablanda el tejido."
        }
        "Dimensions and points" => "Medidas y puntos",
        "Display options" => "Opciones de visualización",
        "Drag an outline · release to preview · orange edge closes the stroke · Esc: cancel" => {
            "Arrastra un contorno · suelta para previsualizar · el borde naranja cierra el trazo · Esc: cancelar"
        }
        "EDIT SEAM" => "EDITAR COSTURA",
        "Ease" => "Holgura",
        "Edge start · 0 mm" => "Inicio del borde · 0 mm",
        "Expand" => "Ampliar",
        "Fabric" => "Tejido",
        "Files & formats" => "Archivos y formatos",
        "Frame all" => "Encuadrar todo",
        "Free patterns · Web" => "Patrones gratuitos · Web",
        "Global" => "Global",
        "Gradient" => "Degradado",
        "Hip" => "Cadera",
        "Hybrid VBD / OGC · frictionless · uncalibrated materials" => {
            "VBD / OGC híbrido · sin rozamiento · materiales sin calibrar"
        }
        "Hybrid VBD / OGC · lagged Coulomb friction · uncalibrated materials" => {
            "VBD / OGC híbrido · rozamiento de Coulomb diferido · materiales sin calibrar"
        }
        "Lengths differ. Adjust the ranges or explicitly allow easing." => {
            "Las longitudes difieren. Ajusta los tramos o permite el embebido de forma explícita."
        }
        "Mirrors and booleans" => "Simetrías y booleanas",
        "Motion / jitter" => "Movimiento / temblor",
        "No PNG images in this folder yet." => "Todavía no hay imágenes PNG en esta carpeta.",
        "No avatars (.obj, .gltf, .glb) in this folder yet." => {
            "Todavía no hay avatares (.obj, .gltf, .glb) en esta carpeta."
        }
        "No project files (.json) in this folder yet." => {
            "Todavía no hay archivos de proyecto (.json) en esta carpeta."
        }
        "PICK THE END OF THIS RANGE" => "ELIGE EL FINAL DE ESTE TRAMO",
        "Panels · Shift to add" => "Piezas · Mayús para añadir",
        "Piece" => "Pieza",
        "Points · Shift to add" => "Puntos · Mayús para añadir",
        "Ready · Space to start the simulation" => "Listo · Espacio para iniciar la simulación",
        "Rulers hidden while the board is rotated" => {
            "Reglas ocultas mientras el tablero está girado"
        }
        "SIMULATION PAUSED" => "SIMULACIÓN EN PAUSA",
        "Shapes" => "Formas",
        "Shoulder height" => "Altura de hombros",
        "Shoulders" => "Hombros",
        "Simulation" => "Simulación",
        "Sleeve" => "Manga",
        "Sleeve opening" => "Bocamanga",
        "Static OBJ, STL, PLY, COLLADA or FBX objects the cloth rests on or drapes over." => {
            "Objetos estáticos OBJ, STL, PLY, COLLADA o FBX sobre los que la tela se apoya o cae."
        }
        "Tint frozen and deactivated pieces" => "Teñir las piezas congeladas y desactivadas",
        "Turns about the bone's joint, around the world axes at rest; children follow." => {
            "Gira sobre la articulación del hueso, alrededor de los ejes del mundo en reposo; los hijos la siguen."
        }
        "Waist" => "Cintura",
        "centre" => "centro",
        "end" => "final",
        "longer" => "más largo",
        "shorter" => "más corto",
        "start" => "inicio",
        "Paint visible faces · Shift: erase · right drag: orbit · middle drag: pan · wheel: zoom" => {
            "Pinta caras visibles · Mayús: borrar · arrastre derecho: orbitar · arrastre central: desplazar · rueda: ampliar"
        }
        "G: move · R: rotate · X/Y/Z rings · Shift: 15° · Esc: cancel · right drag: orbit · middle drag: pan · wheel: zoom toward the cursor" => {
            "G: mover · R: girar · anillos X/Y/Z · Mayús: 15° · Esc: cancelar · arrastre derecho: orbitar · arrastre central: desplazar · rueda: ampliar hacia el cursor"
        }
        "Click boundaries to sew · right drag: orbit · middle drag: pan · wheel: zoom toward the cursor" => {
            "Haz clic en bordes para coser · arrastre derecho: orbitar · arrastre central: desplazar · rueda: ampliar hacia el cursor"
        }
        "Left: grab the fabric · right drag: orbit · middle drag: pan · wheel: zoom toward the cursor" => {
            "Izquierdo: agarrar el tejido · arrastre derecho: orbitar · arrastre central: desplazar · rueda: ampliar hacia el cursor"
        }
        "Graphics are moved on the 2D board · right drag: orbit · middle drag: pan · wheel: zoom toward the cursor" => {
            "Los gráficos se mueven en el tablero 2D · arrastre derecho: orbitar · arrastre central: desplazar · rueda: ampliar hacia el cursor"
        }
        "Select a boundary · right drag: orbit · middle drag: pan · wheel: zoom toward the cursor" => {
            "Selecciona un borde · arrastre derecho: orbitar · arrastre central: desplazar · rueda: ampliar hacia el cursor"
        }
        "Alt + left drag: rotate · middle or right drag: pan · wheel: zoom toward the cursor · [ and ]: rotate 15° · Home: reset view" => {
            "Alt + arrastre izquierdo: girar · arrastre central o derecho: desplazar · rueda: ampliar hacia el cursor · [ y ]: girar 15° · Inicio: restablecer vista"
        }
        "Two-finger scroll: pan · pinch or Cmd/Ctrl+scroll: zoom · Alt + left drag: rotate · [ and ]: rotate 15° · Home: reset view" => {
            "Dos dedos: desplazar · pellizco o Cmd/Ctrl+rueda: ampliar · Alt + arrastre izquierdo: girar · [ y ]: girar 15° · Inicio: restablecer vista"
        }
        "Paint visible faces · Shift: erase · two-finger scroll or Option/Alt+drag: orbit · Shift+scroll: pan · pinch/Cmd+scroll: zoom" => {
            "Pinta caras visibles · Mayús: borrar · dos dedos u Opción/Alt+arrastre: orbitar · Mayús+desplazamiento: desplazar · pellizco/Cmd+rueda: ampliar"
        }
        "G: move · R: rotate · X/Y/Z rings · Shift: 15° · Esc: cancel · two-finger scroll or Option/Alt+drag: orbit · Shift+scroll: pan · pinch/Cmd+scroll: zoom" => {
            "G: mover · R: girar · anillos X/Y/Z · Mayús: 15° · Esc: cancelar · dos dedos u Opción/Alt+arrastre: orbitar · Mayús+desplazamiento: desplazar · pellizco/Cmd+rueda: ampliar"
        }
        "Click boundaries to sew · two-finger scroll or Option/Alt+drag: orbit · Shift+scroll: pan · pinch/Cmd+scroll: zoom" => {
            "Haz clic en bordes para coser · dos dedos u Opción/Alt+arrastre: orbitar · Mayús+desplazamiento: desplazar · pellizco/Cmd+rueda: ampliar"
        }
        "Left: grab the fabric · two-finger scroll or Option/Alt+drag: orbit · Shift+scroll: pan · pinch/Cmd+scroll: zoom" => {
            "Izquierdo: agarrar el tejido · dos dedos u Opción/Alt+arrastre: orbitar · Mayús+desplazamiento: desplazar · pellizco/Cmd+rueda: ampliar"
        }
        "Graphics are moved on the 2D board · two-finger scroll or Option/Alt+drag: orbit · Shift+scroll: pan · pinch/Cmd+scroll: zoom" => {
            "Los gráficos se mueven en el tablero 2D · dos dedos u Opción/Alt+arrastre: orbitar · Mayús+desplazamiento: desplazar · pellizco/Cmd+rueda: ampliar"
        }
        "Select a boundary · two-finger scroll or Option/Alt+drag: orbit · Shift+scroll: pan · pinch/Cmd+scroll: zoom" => {
            "Selecciona un borde · dos dedos u Opción/Alt+arrastre: orbitar · Mayús+desplazamiento: desplazar · pellizco/Cmd+rueda: ampliar"
        }
        "Navigation" => "Navegación",
        "Trackpad" => "Panel táctil",
        "Mouse" => "Ratón",
        "Trackpad: two-finger pan (2D) or orbit (3D), Shift+scroll pans 3D, pinch or Cmd/Ctrl+scroll zooms, Option/Alt+drag orbits 3D. Mouse: wheel zooms, middle or right drag pans or orbits." => {
            "Panel táctil: dos dedos desplazan (2D) u orbitan (3D), Mayús+desplazamiento desplaza 3D, pellizco o Cmd/Ctrl+rueda amplía, Opción/Alt+arrastre orbita 3D. Ratón: la rueda amplía, arrastre central o derecho desplaza u orbita."
        }
        "Box" => "Recuadro",
        "Clipboard" => "Portapapeles",
        "Copy panels" => "Copiar piezas",
        "Ctrl+C · copy panels and seams between them" => {
            "Ctrl+C · copia las piezas y las costuras entre ellas"
        }
        "Drag to select panels or contour points across multiple panels. Shift adds." => {
            "Arrastra para seleccionar piezas o puntos del contorno en varias piezas. Mayús añade."
        }
        "Draw a freehand selection on the board. Shift adds to the selection." => {
            "Dibuja a mano alzada una selección en el tablero. Mayús añade a la selección."
        }
        "Lasso" => "Lazo",
        "Lasso is too complex; draw a shorter, simpler shape" => {
            "El lazo es demasiado complejo; dibuja una forma más corta y sencilla"
        }
        "New arrangement · run to assemble the seams" => {
            "Nueva colocación · simula para montar las costuras"
        }
        "Panels" => "Piezas",
        "Panels pasted · internal seams retained · arrange copies in 3D before simulation · Ctrl+Z to undo" => {
            "Piezas pegadas · se conservan las costuras internas · coloca las copias en 3D antes de simular · Ctrl+Z para deshacer"
        }
        "Paste the last copied panels · Ctrl+V reads the system clipboard" => {
            "Pega las últimas piezas copiadas · Ctrl+V lee el portapapeles del sistema"
        }
        "Points" => "Puntos",
        "points" => "puntos",
        "panels" => "piezas",
        // Edits, as the history lists them.
        "Construct point" => "Construir punto",
        "Freehand piece" => "Pieza a mano alzada",
        "Lay out pieces" => "Distribuir piezas",
        "Add shape" => "Añadir forma",
        "Mirror" => "Simetría",
        "Linked mirror" => "Simetría enlazada",
        "Boolean" => "Booleana",
        "Internal line" => "Línea interna",
        "Remove line" => "Quitar línea",
        "Ruffle" => "Volante",
        "Draw piece" => "Dibujar pieza",
        "Place piece" => "Colocar pieza",
        "Arrange pieces" => "Colocar piezas",
        "Move pieces in 3D" => "Mover piezas en 3D",
        "Edit outline" => "Editar contorno",
        "Resize piece" => "Cambiar tamaño de la pieza",
        "Anchor piece" => "Anclar pieza",
        "Move points" => "Mover puntos",
        "Move point groups" => "Mover grupos de puntos",
        "Nudge" => "Desplazar",
        "Add point" => "Añadir punto",
        "Curve point" => "Punto de curva",
        "Target length" => "Longitud objetivo",
        "Seam allowance" => "Margen de costura",
        "Notch" => "Piquete",
        "Remove notch" => "Quitar piquete",
        "Move piece in 2D" => "Mover pieza en 2D",
        "Transform on the board" => "Transformar en el tablero",
        "Delete piece" => "Borrar pieza",
        "Delete pieces" => "Borrar piezas",
        "Archive pieces" => "Archivar piezas",
        "Cut and sew" => "Cortar y coser",
        "Replace outline" => "Reemplazar contorno",
        "Slash and spread" => "Abrir y separar",
        "Trim line" => "Recortar línea",
        "Extend line" => "Prolongar línea",
        "Split along line" => "Dividir por la línea",
        "Unfold" => "Desplegar",
        "Merge along seam" => "Unir por la costura",
        "Restore archived" => "Recuperar archivadas",
        "Delete archived" => "Borrar archivadas",
        "Sew segments" => "Coser segmentos",
        "Remove seam" => "Quitar costura",
        "Fabric appearance" => "Apariencia del tejido",
        "Internal shape" => "Forma interna",
        "Cut hole" => "Recortar hueco",
        "Fill hole" => "Rellenar hueco",
        "Transform points" => "Transformar puntos",
        "Align points" => "Alinear puntos",
        "Align pieces" => "Alinear piezas",
        "Distribute pieces" => "Distribuir piezas",
        "Set length" => "Fijar longitud",
        "Match up" => "Emparejar",
        "Clone shape as piece" => "Clonar forma como pieza",
        "Clone outline as shape" => "Clonar contorno como forma",
        "Offset as lines" => "Desfase como líneas",
        "Perpendicular line" => "Línea perpendicular",
        "Clean up points" => "Limpiar puntos",
        "Group lines" => "Agrupar líneas",
        "Ungroup lines" => "Desagrupar líneas",
        "Optimize curve points" => "Optimizar puntos de curva",
        "Lock on the board" => "Bloquear en el tablero",
        "Flip faces" => "Invertir caras",
        "Seam fold" => "Pliegue de costura",
        "Line fold" => "Pliegue de línea",
        "Line elastic" => "Elástico de línea",
        "Shrink" => "Encogimiento",
        "Graphic" => "Gráfico",
        "Remove graphic" => "Quitar gráfico",
        "Trim" => "Avío",
        "Remove trim" => "Quitar avío",
        "Repeat trim" => "Repetir avío",
        "Unpin" => "Quitar alfiler",
        "Unsolidify" => "Quitar solidificar",
        "Load" => "Cargar",
        "Unfasten buttons" => "Desabrochar botones",
        "Start" => "Inicio",
        "edits are kept · pick one to go back to it" => {
            "ediciones se conservan · elige una para volver a ella"
        }
        "Undone · pick it to redo up to here" => "Deshecha · elígela para rehacer hasta aquí",
        "Shrink warp" => "Encogimiento urdimbre",
        "Shrink weft" => "Encogimiento trama",
        // Object browser.
        "Posed" => "En pose",
        "keys" => "claves",
        "Object" => "Objeto",
        "Garment" => "Prenda",
        "Fabrics" => "Tejidos",
        "Seams" => "Costuras",
        "Select the pieces cut from this fabric" => "Selecciona las piezas cortadas de este tejido",
        "Tacks" => "Hilvanes",
        "Internal lines with folds" => "Líneas internas con pliegue",
        "Elastic lines" => "Líneas elásticas",
        "Archived pieces" => "Piezas archivadas",
        "frozen" => "congelada",
        "deactivated" => "desactivada",
        "solidified" => "solidificada",
        "strengthened" => "reforzada",
        "locked in 2D" => "bloqueada en 2D",
        "flipped" => "invertida",
        "layer" => "capa",
        "pieces" => "piezas",
        "Drag a box to pin every visible point inside it" => {
            "Arrastra un recuadro para fijar cada punto visible dentro"
        }
        "Draw around the cloth to pin every visible point inside · Cmd+drag removes the pins inside" => {
            "Dibuja alrededor de la tela para fijar cada punto visible dentro · Cmd+arrastrar quita los alfileres de dentro"
        }
        "No visible cloth inside the lasso" => "No hay tela visible dentro del lazo",
        "selected · Shift-click: toggle · Shift-drag: add\nHold L + drag: lasso · Ctrl/Cmd: subtract · Alt: through\nMoved pieces keep their drape" => {
            "seleccionadas · Mayús+clic: alternar · Mayús+arrastrar: añadir\nMantén L + arrastrar: lazo · Ctrl/Cmd: restar · Alt: a través\nLas piezas movidas conservan su drapeado"
        }
        "Click the cloth to pin a point where it is · drag a box to pin an area · click a pin to remove it · Cmd+drag removes the pins in a box · drag a pin to move its pinned area" => {
            "Haz clic en la tela para fijar un punto donde está · arrastra un recuadro para fijar una zona · haz clic en un alfiler para quitarlo · Cmd+arrastrar quita los alfileres de un recuadro · arrastra un alfiler para mover su zona fijada"
        }
        "moved · the cloth follows them when simulated" => {
            "movidos · la tela los sigue al simular"
        }
        "Move pins" => "Mover alfileres",
        "Skirt from measurements…" => "Falda por medidas…",
        "Skirt from measurements" => "Falda por medidas",
        "Hip depth" => "Profundidad de cadera",
        "Flare" => "Vuelo",
        "Waist height" => "Altura de cintura",
        "Waist, hip, depths, length and placement from the current avatar" => {
            "Cintura, cadera, profundidades, largo y colocación del avatar actual"
        }
        "Replace the garment with this skirt" => "Sustituye la prenda por esta falda",
        "Skirt drafted from the measurements" => "Falda trazada a partir de las medidas",
        "Trousers from measurements…" => "Pantalón por medidas…",
        "Trousers from measurements" => "Pantalón por medidas",
        "Rise" => "Tiro",
        "Leg opening" => "Bajo de pierna",
        "Waist, hip, depths, rise, length and placement from the current avatar" => {
            "Cintura, cadera, profundidades, tiro, largo y colocación del avatar actual"
        }
        "Replace the garment with these trousers" => "Sustituye la prenda por este pantalón",
        "Trousers drafted from the measurements" => "Pantalón trazado a partir de las medidas",
        "Arm length" => "Largo de brazo",
        "Inseam" => "Entrepierna",
        "The legs do not part below the pelvis" => "Las piernas no se separan bajo la pelvis",
        // Command palette.
        "Start or pause simulation" => "Iniciar o pausar la simulación",
        "Advance one simulation step" => "Avanzar un paso de simulación",
        "Reset flat arrangement" => "Restablecer la colocación plana",
        "Export session artifacts" => "Exportar los archivos de la sesión",
        "Toggle properties inspector" => "Mostrar u ocultar el inspector de propiedades",
        "Reset workspace layout" => "Restablecer la distribución del espacio de trabajo",
        "Open preferences" => "Abrir preferencias",
        "Load T-shirt example" => "Cargar el ejemplo de camiseta",
        "Load dress example" => "Cargar el ejemplo de vestido",
        "Select and edit" => "Seleccionar y editar",
        "Draw pattern" => "Dibujar patrón",
        "Draw freehand pattern" => "Dibujar patrón a mano alzada",
        "Draw rectangle" => "Dibujar rectángulo",
        "Draw ellipse" => "Dibujar elipse",
        "Draw arc sector" => "Dibujar sector de arco",
        "Draw internal line" => "Dibujar línea interna",
        "Sew boundaries" => "Coser bordes",
        "Move panel in 3D" => "Mover pieza en 3D",
        "Rotate panel in 3D" => "Girar pieza en 3D",
        "Measure on 2D board" => "Medir en el tablero 2D",
        "Lock selected pieces in 2D" => "Bloquear en 2D las piezas seleccionadas",
        "Lock all pieces in 2D" => "Bloquear en 2D todas las piezas",
        "Unlock all pieces in 2D" => "Desbloquear en 2D todas las piezas",
        "Lock all internal lines in 2D" => "Bloquear en 2D todas las líneas internas",
        "Unlock all internal lines in 2D" => "Desbloquear en 2D todas las líneas internas",
        "Invert piece selection" => "Invertir la selección de piezas",
        "Reset 3D arrangement of selected pieces" => {
            "Restablecer la colocación 3D de las piezas seleccionadas"
        }
        "Save project as…" => "Guardar proyecto como…",
        "Import avatar…" => "Importar avatar…",
        "Import DXF patterns…" => "Importar patrones DXF…",
        "Import DXF-AAMA / ASTM patterns…" => "Importar patrones DXF-AAMA / ASTM…",
        "Export DXF-AAMA / ASTM patterns…" => "Exportar patrones DXF-AAMA / ASTM…",
        "DXF-AAMA / ASTM patterns…" => "Patrones DXF-AAMA / ASTM…",
        "DXF-AAMA / ASTM patterns" => "Patrones DXF-AAMA / ASTM",
        "Import DXF-AAMA / ASTM patterns" => "Importar patrones DXF-AAMA / ASTM",
        "Dialect" => "Dialecto",
        "Garment size" => "Talla",
        "Metric (mm)" => "Métrico (mm)",
        "English (inches)" => "Inglés (pulgadas)",
        "Only the selected pieces" => "Solo las piezas seleccionadas",
        "Pieces to cut" => "Piezas a cortar",
        "As drawn, and mirrored (the file's Quantity: R,L)." => {
            "Tal como están y en espejo (el Quantity: R,L del archivo)."
        }
        "Each piece is a block with its cut and sew lines, notches, grain line, name, size and quantity. Curves are written as points within 0.25 mm. No grading yet." => {
            "Cada pieza es un bloque con su línea de corte y de costura, piquetes, línea de hilo, nombre, talla y cantidad. Las curvas se escriben como puntos a menos de 0,25 mm. Aún sin escalado de tallas."
        }
        "Save DXF…" => "Guardar DXF…",
        "Choose DXF…" => "Elegir DXF…",
        "mm per unit (blank = file units)" => "mm por unidad (vacío = unidades del archivo)",
        "Update" => "Actualizar",
        "Scale changed — update and review again" => {
            "Cambió la escala: actualiza y revisa otra vez"
        }
        "sample size" => "talla base",
        "size" => "talla",
        "boundaries" => "bordes",
        "notches" => "piquetes",
        "grain" => "hilo",
        "seam allowance" => "margen de costura",
        "Not imported" => "No se importa",
        "Mesh spacing (mm, 3–500)" => "Separación de malla (mm, 3–500)",
        "The sew line becomes the piece; the cut line becomes its seam allowance. Pieces arrive unsewn, to the right of the avatar." => {
            "La línea de costura es la pieza; la de corte, su margen de costura. Las piezas llegan sin coser, a la derecha del avatar."
        }
        "Import the selected pieces; what is listed above stays out" => {
            "Importar las piezas elegidas; lo listado arriba se queda fuera"
        }
        "Add pieces" => "Añadir piezas",
        "Import SVG patterns…" => "Importar patrones SVG…",
        "Front view" => "Vista frontal",
        "Back view" => "Vista trasera",
        "View of the avatar's right side" => "Vista del lado derecho del avatar",
        "View of the avatar's left side" => "Vista del lado izquierdo del avatar",
        "Top view" => "Vista superior",
        "Bottom view" => "Vista inferior",
        "Three-quarter view, avatar's right" => "Vista tres cuartos, derecha del avatar",
        "Three-quarter view, avatar's left" => "Vista tres cuartos, izquierda del avatar",
        "Select all pieces" => "Seleccionar todas las piezas",
        "Copy pieces" => "Copiar piezas",
        "Paste pieces" => "Pegar piezas",
        "Delete selected pieces" => "Borrar las piezas seleccionadas",
        "Deactivate pieces" => "Desactivar piezas",
        "Deactivate pieces and their seams" => "Desactivar piezas y sus costuras",
        "Activate pieces" => "Activar piezas",
        "Freeze pieces" => "Congelar piezas",
        "Unfreeze pieces" => "Descongelar piezas",
        "Strengthen pieces" => "Reforzar piezas",
        "Solidify pieces" => "Solidificar piezas",
        "Flip piece normals" => "Invertir las caras de las piezas",
        "Add a button" => "Añadir un botón",
        "Add a buttonhole" => "Añadir un ojal",
        "Add a graphic…" => "Añadir un gráfico…",
        "Cut and sew along the selected line" => "Cortar y coser por la línea seleccionada",
        "Replace the outline with the selected shape" => {
            "Reemplazar el contorno por la forma seleccionada"
        }
        "Slash and spread along the selected line" => "Abrir y separar por la línea seleccionada",
        "Merge the pieces of the selected seam" => "Unir las piezas de la costura seleccionada",
        "Unfold the piece across the selected segment" => {
            "Desplegar la pieza sobre el segmento seleccionado"
        }
        "Extend the selected line to the outline" => {
            "Prolongar la línea seleccionada hasta el contorno"
        }
        "Add a diamond dart to the selected piece" => {
            "Añadir una pinza en rombo a la pieza seleccionada"
        }
        "Avatar pose…" => "Pose del avatar…",
        "Show the avatar's skeleton" => "Mostrar el esqueleto del avatar",
        "Put the avatar at rest" => "Poner el avatar en reposo",
        "Delete the scene objects" => "Borrar los objetos de la escena",
        "Play or pause the animation" => "Reproducir o pausar la animación",
        "Record the cloth along the animation" => "Grabar la tela a lo largo de la animación",
        "Delete the animation" => "Borrar la animación",
        "Export the take as a point cache…" => "Exportar la toma como caché de puntos…",
        "Export the take as an OBJ sequence…" => "Exportar la toma como secuencia OBJ…",
        "Save the 3D view as PNG…" => "Guardar la vista 3D como PNG…",
        "Capture the take as a video…" => "Capturar la toma como vídeo…",
        "Export glTF / GLB…" => "Exportar glTF / GLB…",
        "Export OBJ…" => "Exportar OBJ…",
        "Export the selected pieces as OBJ…" => "Exportar las piezas seleccionadas como OBJ…",
        "Export the take as an MDD cache…" => "Exportar la toma como caché MDD…",
        "Export the take as an MDD cache for Maya or 3ds Max…" => {
            "Exportar la toma como caché MDD para Maya o 3ds Max…"
        }
        "Export USD / USDZ…" => "Exportar USD / USDZ…",
        "Export FBX…" => "Exportar FBX…",
        "Export Alembic…" => "Exportar Alembic…",
        "2D patterns" => "Patrones 2D",
        "Skin" => "Piel",
        "Grey" => "Gris",
        "Board" => "Tablero",
        "Graphite" => "Grafito",
        "locked" => "bloqueada",
        "to cut" => "por cortar",
        "The dark drafting board" => "El tablero de trazado oscuro",
        "Paper / cutting table" => "Papel / mesa de corte",
        "A light cutting-table sheet for the 2D board only; menus and panels stay as they are" => {
            "Una hoja clara de mesa de corte solo para el tablero 2D; menús y paneles no cambian"
        }
        "Pattern information" => "Información del patrón",
        "Mesh" => "Malla",
        "pin" => "alfiler",
        "pins" => "alfileres",
        "tack" => "hilván",
        "tacks" => "hilvanes",
        "Assign" => "Asignar",
        "Copy fabric" => "Copiar tejido",
        "Assign fabric" => "Asignar tejido",
        "A new fabric with the same physics and look, cut from no piece yet" => {
            "Un tejido nuevo con la misma física y aspecto, aún sin piezas"
        }
        "Pick a fabric in the list" => "Elige un tejido de la lista",
        "Cut the selected pieces from the chosen fabric" => {
            "Corta las piezas seleccionadas del tejido elegido"
        }
        "Pick a fabric in the list and select the pieces to cut from it" => {
            "Elige un tejido de la lista y selecciona las piezas que se cortan de él"
        }
        "Face" => "Cara",
        "State" => "Estado",
        "Deactivated" => "Desactivada",
        "Deactivated with seams" => "Desactivada con costuras",
        "Time" => "Tiempo",
        "Simulated time, and whether the solver runs on the graphics card or the processor" => {
            "Tiempo simulado, y si el cálculo corre en la tarjeta gráfica o en el procesador"
        }
        "piece" => "pieza",
        "seam" => "costura",
        "seams" => "costuras",
        "Pattern board" => "Tablero de patrones",
        "Rulers and guides" => "Reglas y guías",
        "Snap to" => "Ajustar a",
        "Lock in 2D" => "Bloquear en 2D",
        "Full-speed falls" => "Caídas a toda velocidad",
        "Pause at rest" => "Pausar en reposo",
        "Tool names under the icons" => "Nombres bajo los iconos",
        "Keyboard shortcuts" => "Atajos de teclado",
        "Quick" => "Rápido",
        "Hint" => "Pista",
        "Tools" => "Herramientas",
        "Search…" => "Buscar…",
        "No command has those keys or that name" => "Ninguna orden tiene esas teclas o ese nombre",
        "The keys of the keyboard map chosen in Settings › Keyboard map. A tool shows its keys when you hover it, too." => {
            "Las teclas del mapa elegido en Ajustes › Mapa de teclas. Cada herramienta muestra también sus teclas al pasar el ratón por encima."
        }
        "Once the cloth has stayed still for half a second, the simulation pauses and stops redrawing, sparing the computer; it carries on by itself at the next change (an edit, a grab, a pose, a setting)" => {
            "Cuando la tela lleva medio segundo quieta, la simulación se pausa y deja de redibujar, para no cansar al ordenador; sigue sola al siguiente cambio (una edición, un tirón, una pose, un ajuste)"
        }
        "At rest · the simulation carries on at the next change" => {
            "En reposo · la simulación sigue al siguiente cambio"
        }
        "Let cloth fall as fast as gravity takes it: a step is split into up to 16 shorter ones while cloth moves fast. Off, it splits into up to 4, enough for sewing and draping, and falling cloth is held to about 0.8 m/s. Settled cloth is unaffected" => {
            "Deja que la tela caiga tan deprisa como la lleva la gravedad: un paso se divide en hasta 16 más cortos mientras la tela se mueve deprisa. Desactivado, se divide en hasta 4, suficiente para coser y drapear, y la tela que cae se frena a unos 0,8 m/s. La tela asentada no cambia"
        }
        "Bones and skin weights" => "Huesos y pesos de la piel",
        "Remove this bone and the bones hanging from it" => {
            "Quitar este hueso y los que cuelgan de él"
        }
        "Add bone" => "Añadir hueso",
        "Click its two ends on the body; it hangs from the nearest bone" => {
            "Haz clic en sus dos extremos sobre el cuerpo; cuelga del hueso más cercano"
        }
        "Click the bone's first end on the body" => {
            "Haz clic en el primer extremo del hueso sobre el cuerpo"
        }
        "Click the bone's other end" => "Haz clic en el otro extremo del hueso",
        "Paint weights" => "Pintar pesos",
        "Drag on the body to make the skin there follow the selected bone" => {
            "Arrastra sobre el cuerpo para que la piel de esa zona siga al hueso seleccionado"
        }
        "Painting" => "Pintando",
        "Radius" => "Radio",
        "Clear painted weights" => "Borrar los pesos pintados",
        "Apply and restart uses the new bones and weights." => {
            "«Aplicar y reiniciar» usa los huesos y pesos nuevos."
        }
        "Click on the body" => "Haz clic en el cuerpo",
        "Trace a piece on the body (3D pen)" => "Trazar una pieza sobre el cuerpo (lápiz 3D)",
        "Make piece" => "Crear pieza",
        "Remove last point" => "Quitar el último punto",
        "3D pen cancelled" => "Lápiz 3D cancelado",
        "Show the avatar to trace on it" => "Muestra el avatar para trazar sobre él",
        "Click on the body to trace a piece · Enter makes it · Backspace removes the last point · Esc cancels" => {
            "Haz clic en el cuerpo para trazar una pieza · Intro la crea · Retroceso quita el último punto · Esc cancela"
        }
        "Close the line and flatten the part of the body it encloses into a new piece" => {
            "Cierra la línea y aplana la parte del cuerpo que encierra en una pieza nueva"
        }
        "Click on the body to add a point" => "Haz clic en el cuerpo para añadir un punto",
        "Pick at least three points on the body" => "Elige al menos tres puntos en el cuerpo",
        "The line crosses or touches itself; pick points further apart" => {
            "La línea se cruza o se toca a sí misma; elige puntos más separados"
        }
        "The enclosed part of the body has holes; draw around them" => {
            "La parte del cuerpo encerrada tiene agujeros; dibuja rodeándolos"
        }
        "The line does not close off a part of the body" => {
            "La línea no encierra una parte del cuerpo"
        }
        "Key fabric" => "Clave de tela",
        "Fabric keys" => "Claves de tela",
        "Key the selected pieces' pressure and shrinkage, as set in their Piece tab, at this time; recording changes them from key to key" => {
            "Pone una clave con la presión y el encogimiento de las piezas seleccionadas, tal como están en su pestaña Pieza, en este instante; al grabar cambian de clave en clave"
        }
        "Select the pieces to key first" => "Selecciona primero las piezas que quieres animar",
        "Save the 2D patterns at 1:1…" => "Guardar los patrones 2D a 1:1…",
        "2D patterns at 1:1" => "Patrones 2D a 1:1",
        "Paper" => "Papel",
        "A4" => "A4",
        "A3" => "A3",
        "Letter" => "Carta",
        "One sheet" => "Una sola hoja",
        "A0 (print shop)" => "A0 (copistería)",
        "36 × 48 in (print shop)" => "36 × 48 in (copistería)",
        "Plotter roll, 24 in" => "Rollo de plóter, 24 in",
        "Plotter roll, 36 in" => "Rollo de plóter, 36 in",
        "Plotter roll, 42 in" => "Rollo de plóter, 42 in",
        "Projector" => "Proyector",
        "Pieces at actual size on one page as large as the pattern, for a plotter or a print shop." => {
            "Piezas a tamaño real en una página tan grande como el patrón, para un plóter o una copistería."
        }
        "Pieces at actual size in light lines on black, to project onto the cutting table. Zoom until the test square measures 50 mm." => {
            "Piezas a tamaño real en líneas claras sobre negro, para proyectar sobre la mesa de corte. Ajusta el zoom hasta que el cuadro de prueba mida 50 mm."
        }
        "Pieces at actual size in strips down the roll, framed and matched by triangles." => {
            "Piezas a tamaño real en tiras a lo largo del rollo, con marco y casadas por triángulos."
        }
        "Pieces at actual size, tiled over framed pages: trim along the frames and tape the pages so the triangles with the same names make diamonds." => {
            "Piezas a tamaño real, repartidas en páginas con marco: recorta por los marcos y pega las páginas de modo que los triángulos con el mismo nombre formen rombos."
        }
        "Instructions page first, with the test square and the page map" => {
            "Primero una página de instrucciones, con el cuadro de prueba y el mapa de páginas"
        }
        "Every page has a 50 mm test square. Print at 100 % (actual size), never “fit to page”." => {
            "Cada página lleva un cuadro de prueba de 50 mm. Imprime al 100 % (tamaño real), nunca «ajustar a la página»."
        }
        "Check the printer" => "Comprobar la impresora",
        "If the test square prints a little off at 100 %, print the check page on this paper, measure its 100 mm square and type what you measured. It is kept for this paper." => {
            "Si el cuadro de prueba sale un poco desviado al 100 %, imprime la página de comprobación en este papel, mide su cuadro de 100 mm y escribe lo que mediste. Se guarda para este papel."
        }
        "Save the check page…" => "Guardar la página de comprobación…",
        "Measured across" => "Medido a lo ancho",
        "Measured down" => "Medido a lo alto",
        "No correction: the pattern prints as drawn." => {
            "Sin corrección: el patrón se imprime tal como está dibujado."
        }
        "Corrected for this printer, across and down:" => {
            "Corregido para esta impresora, a lo ancho y a lo alto:"
        }
        "No correction" => "Sin corrección",
        "Printer check page saved: print it at 100 % and measure its square ·" => {
            "Página de comprobación guardada: imprímela al 100 % y mide su cuadro ·"
        }
        "Save PDF…" => "Guardar PDF…",
        "Save SVG (one sheet)…" => "Guardar SVG (una hoja)…",
        "Commands" => "Órdenes",
        "Search actions · arrow keys / Page Up Down navigate · Enter run · Esc close" => {
            "Busca acciones · flechas / Re Pág Av Pág para moverse · Intro ejecuta · Esc cierra"
        }
        "Search commands…" => "Buscar órdenes…",
        "No matching commands" => "Ninguna orden coincide",
        "Close" => "Cerrar",
        "No garment document is loaded" => "No hay ningún documento de prenda cargado",
        "Select a panel first" => "Selecciona antes una pieza",
        "The simulation worker is unavailable" => "El proceso de simulación no está disponible",
        "Local export storage is unavailable" => {
            "El almacenamiento local de exportación no está disponible"
        }
        "Pause simulation before stepping" => "Pausa la simulación antes de avanzar paso a paso",
        "The previous simulation step is still pending" => {
            "El paso de simulación anterior aún no ha terminado"
        }
        // Fabric tab.
        "A different colour on the fabric's back face, as on a lining or a two-tone fabric" => {
            "Un color distinto en el revés del tejido, como en un forro o un tejido de dos tonos"
        }
        "Area weight" => "Gramaje",
        "Back color" => "Color del revés",
        "Bending warp" => "Flexión urdimbre",
        "Bending weft" => "Flexión trama",
        "Choose a fabric type" => "Elige un tipo de tejido",
        "Color (sRGB)" => "Color (sRGB)",
        "Custom color and roughness" => "Color y rugosidad propios",
        "Draw the cloth this thick, with a rim along its outline; the simulation is unchanged" => {
            "Dibuja la tela con este grosor y un canto en su contorno; la simulación no cambia"
        }
        "Eyedropper: click a piece in the 3D view to take its colour" => {
            "Cuentagotas: haz clic en una pieza de la vista 3D para tomar su color"
        }
        "Image…" => "Imagen…",
        "Internal damping" => "Amortiguación interna",
        "Knit" => "Punto",
        "Look thickness" => "Grosor visual",
        "Measurement source" => "Origen de la medida",
        "None" => "Ninguno",
        "Pick" => "Tomar",
        "Plain" => "Tafetán",
        "Repeat" => "Repetición",
        "Repeat an image over the fabric along its grain" => {
            "Repite una imagen sobre el tejido siguiendo el hilo"
        }
        "Roughness" => "Rugosidad",
        "Satin" => "Raso",
        "Shared by panels using this fabric. Does not change its mechanics." => {
            "Común a las piezas de este tejido. No cambia su mecánica."
        }
        "Shear" => "Cizalla",
        "Thickness" => "Grosor",
        "Thread spacing" => "Separación de hilos",
        "Twill" => "Sarga",
        "Warp" => "Urdimbre",
        "Warp/weft membrane" => "Membrana urdimbre/trama",
        "Weave" => "Ligamento",
        "Weave contrast" => "Contraste del ligamento",
        "Weft" => "Trama",
        "image" => "imagen",
        "sRGB byte (0-255). Apply appearance to commit." => {
            "Byte sRGB (0-255). Aplicar apariencia para confirmarlo."
        }
        "Apply appearance" => "Aplicar apariencia",
        "Mass: panel" => "Masa: pieza",
        "garment" => "prenda",
        "Search actions · Ctrl/Cmd+Shift+P" => "Buscar acciones · Ctrl/Cmd+Mayús+P",
        // Status messages set outside the editor windows.
        "Dynamic simulation · OGC contacts" => "Simulación dinámica · contactos OGC",
        "Draft metadata updated" => "Datos del borrador actualizados",
        "Edit applied · edited pieces keep their 3D shape · ready to simulate" => {
            "Edición aplicada · las piezas editadas conservan su forma 3D · lista para simular"
        }
        "Edit applied · the edited piece starts flat again: keeping its 3D shape would start inside the avatar or itself" => {
            "Edición aplicada · la pieza editada vuelve a empezar plana: conservar su forma 3D la haría empezar dentro del avatar o de sí misma"
        }
        "Edit applied · unchanged panels retained · ready to simulate" => {
            "Edición aplicada · se conservan las piezas sin cambios · lista para simular"
        }
        "2D layout changed · 3D state preserved" => {
            "Distribución 2D cambiada · estado 3D conservado"
        }
        "Avatar replaced · drape reset · save to keep the imported asset" => {
            "Avatar sustituido · drapeado reiniciado · guarda para conservar el recurso importado"
        }
        "My poses" => "Mis poses",
        "Use this pose · right-click to delete it" => {
            "Usar esta pose · clic derecho para borrarla"
        }
        "Pose name" => "Nombre de la pose",
        "Save pose" => "Guardar pose",
        "Keep this pose under its name for every project" => {
            "Guarda esta pose con su nombre para todos los proyectos"
        }
        "Arms down" => "Brazos abajo",
        "T-pose" => "Pose en T",
        "Arms forward" => "Brazos al frente",
        "Relaxed" => "Relajada",
        "Step" => "Paso",
        "Key at" => "Clave en",
        "Keep this position and turn at the animation's current time; while recording, the object moves from key to key" => {
            "Guarda esta posición y giro en el instante actual de la animación; al grabar, el objeto va de clave en clave"
        }
        "Clear keys" => "Borrar claves",
        "Keys" => "Claves",
        "Objects and other avatars the cloth rests on or drapes over (OBJ, glTF, FBX, STL, PLY, COLLADA, Alembic or USD); with keys they move while the animation records." => {
            "Objetos y otros avatares sobre los que la tela se apoya o cae (OBJ, glTF, FBX, STL, PLY, COLLADA, Alembic o USD); con claves se mueven mientras se graba la animación."
        }
        "Key wind" => "Clave de viento",
        "Key gravity" => "Clave de gravedad",
        "Key the scene's wind, as set in Simulation, at this time; recording blows it from key to key" => {
            "Pone como clave en este instante el viento de la escena, tal como está en Simulación; al grabar sopla de clave en clave"
        }
        "Key the scene's gravity at this time; recording changes it from key to key" => {
            "Pone como clave en este instante la gravedad de la escena; al grabar cambia de clave en clave"
        }
        "Wind and gravity keys" => "Claves de viento y gravedad",
        "Import a BVH motion…" => "Importar un movimiento BVH…",
        "Motion (BVH)…" => "Movimiento (BVH)…",
        "Relief (mm)" => "Relieve (mm)",
        "Bright parts of the image stand out by this much; 0 is flat" => {
            "Las partes claras de la imagen sobresalen esto; 0 es plano"
        }
        "The colours tint the image: white shows it as it is." => {
            "Los colores tiñen la imagen: el blanco la muestra tal cual."
        }
        "Normal map" => "Mapa de normales",
        "Roughness map" => "Mapa de rugosidad",
        "An image of the surface's normals over one repeat: red along it, green up it, blue out of the cloth" => {
            "Una imagen de las normales de la superficie en una repetición: rojo a lo largo, verde hacia arriba, azul hacia fuera de la tela"
        }
        "A grey image of the roughness over one repeat: black glossy, white matt" => {
            "Una imagen gris de la rugosidad en una repetición: negro brillante, blanco mate"
        }
        "Map staged · Apply appearance to show it" => {
            "Mapa preparado · Aplicar apariencia para mostrarlo"
        }
        "Metalness" => "Metalicidad",
        "0 for cloth, 1 for bare metal (foil, lamé); a metalness map replaces it" => {
            "0 para tela, 1 para metal desnudo (lámina, lamé); un mapa de metalicidad la sustituye"
        }
        "Metalness map" => "Mapa de metalicidad",
        "Opacity map" => "Mapa de opacidad",
        "Displacement map" => "Mapa de desplazamiento",
        "Ambient occlusion map" => "Mapa de oclusión ambiental",
        "A grey image of the metalness over one repeat: black cloth, white metal" => {
            "Una imagen gris de la metalicidad en una repetición: negro tela, blanco metal"
        }
        "A grey image of the opacity over one repeat, for lace and mesh: the cloth is cut away where it is dark" => {
            "Una imagen gris de la opacidad en una repetición, para encajes y mallas: la tela se recorta donde es oscura"
        }
        "A grey height image over one repeat, black low and white high, drawn as relief seen in depth" => {
            "Una imagen gris de altura en una repetición, negro bajo y blanco alto, dibujada como relieve con profundidad"
        }
        "A grey ambient-occlusion image over one repeat: darkens the light from all around in its creases" => {
            "Una imagen gris de oclusión ambiental en una repetición: oscurece la luz del entorno en sus pliegues"
        }
        "DirectX normal map (flip green)" => "Mapa de normales DirectX (invertir verde)",
        "Tick for maps made the DirectX way (Unreal, some Substance presets); OpenGL maps (Blender, glTF) stay unticked" => {
            "Márcalo para mapas hechos al modo DirectX (Unreal, algunos presets de Substance); los mapas OpenGL (Blender, glTF) quedan sin marcar"
        }
        "Glossiness map (inverted)" => "Mapa de brillo (invertido)",
        "Tick when the map is glossiness: white glossy, black matt" => {
            "Márcalo si el mapa es de brillo: blanco brillante, negro mate"
        }
        "How far the map's white stands above its black; drawn only, the simulation is unchanged" => {
            "Cuánto sobresale el blanco del mapa sobre su negro; solo se dibuja, la simulación no cambia"
        }
        "Texture set" => "Set de texturas",
        "Import…" => "Importar…",
        "From a folder…" => "Desde una carpeta…",
        "From files…" => "Desde archivos…",
        "Import the maps a texture tool exported (Substance Painter, Designer or Sampler, and others): pick a folder or the files. Names ending in BaseColor, Normal, Roughness or Glossiness, Metallic, Height, Opacity and AO are recognised. Substance .sbsar files are not supported: they need Adobe's proprietary engine, so export the maps as images instead" => {
            "Importa los mapas que exportó una herramienta de texturas (Substance Painter, Designer o Sampler, y otras): elige una carpeta o los archivos. Se reconocen los nombres que terminan en BaseColor, Normal, Roughness o Glossiness, Metallic, Height, Opacity y AO. Los archivos .sbsar de Substance no se admiten: necesitan el motor propietario de Adobe, así que exporta los mapas como imágenes"
        }
        "Choose the material to use:" => "Elige el material que usar:",
        "Substance .sbsar files cannot be opened: they need Adobe's proprietary engine. Export the maps as images from Substance and pick those" => {
            "Los archivos .sbsar de Substance no se pueden abrir: necesitan el motor propietario de Adobe. Exporta los mapas como imágenes desde Substance y elige esos"
        }
        "No texture maps recognised: their names need a map suffix such as _BaseColor or _Normal" => {
            "No se reconoció ningún mapa: sus nombres necesitan un sufijo de mapa como _BaseColor o _Normal"
        }
        "Several materials found · choose one under Texture set" => {
            "Se encontraron varios materiales · elige uno en Set de texturas"
        }
        "The texture set has no base colour map: add a texture image first" => {
            "El set de texturas no tiene mapa de color base: añade primero una imagen de textura"
        }
        "Texture set staged" => "Set de texturas preparado",
        "maps" => "mapas",
        "Apply appearance to show it" => "Aplicar apariencia para mostrarlo",
        "Attach all pins to the avatar" => "Sujetar todos los alfileres al avatar",
        "Detach all pins from the avatar" => "Soltar todos los alfileres del avatar",
        "Pins attached to the avatar · they follow it while an animation records" => {
            "Alfileres sujetos al avatar · lo siguen mientras se graba una animación"
        }
        "Pins detached from the avatar" => "Alfileres soltados del avatar",
        "Attach pins to the avatar" => "Sujetar alfileres al avatar",
        "Detach pins from the avatar" => "Soltar alfileres del avatar",
        "Save the garment as a template…" => "Guardar la prenda como plantilla…",
        "Add a garment from a file…" => "Añadir una prenda desde un archivo…",
        "Save the pose to a file…" => "Guardar la pose en un archivo…",
        "Open a pose file…" => "Abrir un archivo de pose…",
        "Pin the cloth inside a box" => "Sujetar la tela dentro de un recuadro",
        "Pin the cloth inside a lasso" => "Sujetar la tela dentro de un lazo",
        "Pin: draw a lasso around the cloth to pin · Cmd+lasso removes pins" => {
            "Alfileres: dibuja un lazo sobre la tela para sujetarla · Cmd+lazo quita alfileres"
        }
        "Pin: drag a box over the cloth to pin · Cmd+drag removes pins" => {
            "Alfileres: arrastra un recuadro sobre la tela para sujetarla · Cmd+arrastrar quita alfileres"
        }
        "That garment has no pieces" => "Esa prenda no tiene piezas",
        "High-resolution garment (10 mm mesh)" => "Prenda en alta resolución (malla de 10 mm)",
        "Low-resolution garment (30 mm mesh)" => "Prenda en baja resolución (malla de 30 mm)",
        "Garment style: textured with thickness" => "Estilo de la prenda: texturizada con grosor",
        "Garment style: textured" => "Estilo de la prenda: texturizada",
        "Garment style: plain colour" => "Estilo de la prenda: color liso",
        "Garment style: translucent" => "Estilo de la prenda: translúcida",
        "Gizmo: world axes" => "Gizmo: ejes globales",
        "Gizmo: the piece's local axes" => "Gizmo: ejes locales de la pieza",
        "Gizmo: screen axes" => "Gizmo: ejes de pantalla",
        "Camera properties" => "Propiedades de la cámara",
        "Pleats along the selected segment" => "Pliegues a lo largo del segmento seleccionado",
        "Fold arrangement: start folded along the selected internal line" => {
            "Colocación plegada: empezar doblada por la línea interna seleccionada"
        }
        "Arrange folded" => "Colocar plegada",
        "Switch every seam back on" => "Volver a activar todas las costuras",
        "Pressure map: what the garment presses on the avatar" => {
            "Mapa de presión: lo que la prenda aprieta sobre el avatar"
        }
        "Pressure on the avatar where the garment touches it: each fibre's tension times the curvature along it" => {
            "Presión sobre el avatar donde la prenda lo toca: la tensión de cada hilo por la curvatura a lo largo de él"
        }
        "Last colour at" => "Último color en",
        "Reset 2D arrangement: lay every piece out flat as on the board" => {
            "Restablecer colocación 2D: colocar todas las piezas planas como en el tablero"
        }
        "There are no pieces to lay out" => "No hay piezas que colocar",
        "Graphic by clicking the cloth: choose a PNG, then click where it goes" => {
            "Gráfico con un clic en la tela: elige un PNG y haz clic donde va"
        }
        "Click the garment where the graphic goes · Esc cancels" => {
            "Haz clic en la prenda donde va el gráfico · Esc cancela"
        }
        "Graphic cancelled" => "Gráfico cancelado",
        "Untitled" => "Sin título",
        "(mirror)" => "(espejo)",
        "Create avatar (MakeHuman)…" => "Crear avatar (MakeHuman)…",
        "Create avatar (MakeHuman)" => "Crear avatar (MakeHuman)",
        "A body from MakeHuman's CC0 shapes, with Anny's settings. The measurements follow the sliders." => {
            "Un cuerpo con las formas CC0 de MakeHuman y los ajustes de Anny. Las medidas siguen a los deslizadores."
        }
        "Ideal" => "Ideales",
        "Uncommon" => "Poco comunes",
        "Bust size" => "Talla de busto",
        "Bust firmness" => "Firmeza del busto",
        "Measurements" => "Medidas",
        "Body proportions" => "Proporciones del cuerpo",
        "Target measurements (cm)" => "Medidas objetivo (cm)",
        "Match base" => "Igualar a la base",
        "Set exact measurements in cm; the generated body is reshaped to match them." => {
            "Indica medidas exactas en cm; el cuerpo generado se ajusta para coincidir con ellas."
        }
        "Reset target measurements to match the base body" => {
            "Restablecer las medidas objetivo para igualar el cuerpo base"
        }
        "Each from −100 % smaller to +100 % larger than the settings make it." => {
            "Cada una de −100 % más chica a +100 % más grande de lo que dan los ajustes."
        }
        "Typical" => "Típico",
        "The typical build for this age and gender" => {
            "La complexión típica para esta edad y género"
        }
        "Random realistic" => "Al azar realista",
        "A build drawn as a real person of this age and gender might have" => {
            "Una complexión al azar, como la que podría tener una persona real de esta edad y género"
        }
        "Shapes, skins, eyes and hair: MakeHuman (CC0). Settings and calibration by age: Anny, NAVER LABS Europe (Apache 2.0)." => {
            "Formas, pieles, ojos y pelo: MakeHuman (CC0). Ajustes y calibración por edad: Anny, NAVER LABS Europe (Apache 2.0)."
        }
        "Underbust" => "Bajo busto",
        "Hips" => "Caderas",
        "Neck" => "Cuello",
        "Neck height" => "Alto del cuello",
        "Shoulder width" => "Ancho de hombros",
        "Front chest width" => "Ancho del pecho",
        "Nape to waist" => "Nuca a cintura",
        "Waist to hip" => "Cintura a cadera",
        "Upper arm" => "Brazo",
        "Upper arm length" => "Largo del brazo",
        "Forearm length" => "Largo del antebrazo",
        "Wrist" => "Muñeca",
        "Thigh" => "Muslo",
        "Upper leg length" => "Largo del muslo",
        "Knee" => "Rodilla",
        "Calf" => "Pantorrilla",
        "Lower leg length" => "Largo de la pierna",
        "Ankle" => "Tobillo",
        "Gender" => "Género",
        "Female" => "Femenino",
        "Male" => "Masculino",
        "Front contour" => "Contorno frontal",
        "Anatomical front projection for fitting men's underwear and trousers" => {
            "Proyección frontal anatómica para ajustar ropa interior y pantalones masculinos"
        }
        "Age" => "Edad",
        " years" => " años",
        "Muscle" => "Musculatura",
        "Weight" => "Peso",
        "Proportions" => "Proporciones",
        "Ancestry" => "Ascendencia",
        "African" => "Africana",
        "Asian" => "Asiática",
        "European" => "Europea",
        "Buttonhole placed · click for another, Esc when done" => {
            "Ojal colocado · clic para otro, Esc para terminar"
        }
        "Button placed · click for another, Esc when done" => {
            "Botón colocado · clic para otro, Esc para terminar"
        }
        "Click on a piece in 2D to place a buttonhole · Esc when done" => {
            "Haz clic en una pieza en 2D para colocar un ojal · Esc para terminar"
        }
        "Click on a piece in 2D to place a button · Esc when done" => {
            "Haz clic en una pieza en 2D para colocar un botón · Esc para terminar"
        }
        "Underwear" => "Ropa interior",
        "Show avatar underwear" => "Mostrar ropa interior del avatar",
        "Show or hide painted underwear on adult avatars; avatars under 18 always wear it" => {
            "Mostrar u ocultar la ropa interior pintada en avatares adultos; los menores de 18 siempre la llevan"
        }
        "Avatar underwear shown" => "Ropa interior del avatar visible",
        "Avatar underwear hidden (adult avatars)" => {
            "Ropa interior del avatar oculta (avatares adultos)"
        }
        "Painted on the skin; it does not change the simulation" => {
            "Pintada en la piel; no cambia la simulación"
        }
        "Always on for avatars under 18 and with a skin" => {
            "Siempre puesta en avatares menores de 18 años y con piel"
        }
        "Hair colour" => "Color de pelo",
        "Natural" => "Natural",
        "Black" => "Negro",
        "Dark brown" => "Castaño oscuro",
        "Medium brown" => "Castaño",
        "Auburn" => "Caoba",
        "Blonde" => "Rubio",
        "Platinum" => "Platino",
        "Side-swept bob" => "Bob ladeado",
        "Braid" => "Trenza",
        "Bob" => "Bob",
        "Afro" => "Afro",
        "Avatar library…" => "Biblioteca de avatares…",
        "Avatar library" => "Biblioteca de avatares",
        "Ready-made avatars with skin, eyes and hair. Use one as it is, or open it in Create avatar to change it." => {
            "Avatares listos con piel, ojos y pelo. Usa uno tal cual o ábrelo en Crear avatar para cambiarlo."
        }
        "Use this avatar" => "Usar este avatar",
        "Use" => "Usar",
        "Customise…" => "Personalizar…",
        "Open it in Create avatar" => "Abrirlo en Crear avatar",
        "Bodies, skins, eyes and hair: MakeHuman (CC0). Settings by age: Anny, NAVER LABS Europe (Apache 2.0)." => {
            "Cuerpos, pieles, ojos y pelo: MakeHuman (CC0). Ajustes por edad: Anny, NAVER LABS Europe (Apache 2.0)."
        }
        "Avatar from the library · confirm to replace the current one" => {
            "Avatar de la biblioteca · confirma para reemplazar el actual"
        }
        "Woman · medium" => "Mujer · mediana",
        "Woman · petite" => "Mujer · menuda",
        "Woman · tall" => "Mujer · alta",
        "Woman · curvy" => "Mujer · curvilínea",
        "Woman · 55" => "Mujer · 55 años",
        "Man · medium" => "Hombre · mediano",
        "Man · slim" => "Hombre · delgado",
        "Man · athletic" => "Hombre · atlético",
        "Man · large" => "Hombre · corpulento",
        "Man · 55" => "Hombre · 55 años",
        "Girl · 8" => "Niña · 8 años",
        "Boy · 8" => "Niño · 8 años",
        "Look" => "Aspecto",
        "Eyes" => "Ojos",
        "Eyebrows" => "Cejas",
        "Eyelashes" => "Pestañas",
        "Hair" => "Pelo",
        "Light skin, woman" => "Piel clara, mujer",
        "Light skin, man" => "Piel clara, hombre",
        "Dark skin, woman" => "Piel oscura, mujer",
        "Dark skin, man" => "Piel oscura, hombre",
        "East Asian skin, woman" => "Piel asiática, mujer",
        "East Asian skin, man" => "Piel asiática, hombre",
        "Light skin, mature woman" => "Piel clara, mujer madura",
        "Light skin, mature man" => "Piel clara, hombre maduro",
        "Dark skin, mature man" => "Piel oscura, hombre maduro",
        "East Asian skin, mature woman" => "Piel asiática, mujer madura",
        "Brown" => "Café",
        "Light brown" => "Café claro",
        "Blue" => "Azules",
        "Green" => "Verdes",
        "Thin" => "Finas",
        "Long" => "Largo",
        "Long lashes" => "Largas",
        "Short" => "Corto",
        "Cropped" => "Muy corto",
        "Ponytail" => "Cola de caballo",
        "Skin, eyes and hair" => "Piel, ojos y pelo",
        "The avatar's skin, eyes and hair, where it has them (library and MakeHuman avatars)" => {
            "La piel, los ojos y el pelo del avatar, si los tiene (avatares de la biblioteca y de MakeHuman)"
        }
        "Make this body, then confirm it like an imported avatar" => {
            "Crear este cuerpo y confirmarlo como un avatar importado"
        }
        "Avatar made from MakeHuman's shapes · confirm to replace the current one" => {
            "Avatar creado con las formas de MakeHuman · confirma para reemplazar el actual"
        }
        "(copy)" => "(copia)",
        "Recovery available" => "Recuperación disponible",
        "Open the last recovery snapshot?" => "¿Abrir la última copia de recuperación?",
        "Edit style line" => "Editar línea de estilo",
        "Move style line" => "Mover línea de estilo",
        "Scale style line" => "Escalar línea de estilo",
        "Draw style line" => "Dibujar línea de estilo",
        "Open trim: a 3D object from a mesh file, fixed where you click a piece" => {
            "Abrir ribete: un objeto 3D de un archivo de malla, fijado donde hagas clic en una pieza"
        }
        "Add avatar: another body or hard object the cloth collides with" => {
            "Añadir avatar: otro cuerpo u objeto rígido con el que choca la tela"
        }
        "Edit style line: drag a garment edge to move its corner or bend it" => {
            "Editar línea de estilo: arrastra un borde de la prenda para mover su esquina o curvarlo"
        }
        "Move style line: drag a garment edge to shift it whole" => {
            "Mover línea de estilo: arrastra un borde de la prenda para desplazarlo entero"
        }
        "Scale style line: drag a garment edge along itself to resize it" => {
            "Escalar línea de estilo: arrastra un borde de la prenda a lo largo de sí mismo para cambiar su largo"
        }
        "Draw style line: click an internal line onto a draped piece" => {
            "Dibujar línea de estilo: marca con clics una línea interna sobre una pieza drapeada"
        }
        "Re-drape: carry the drape from the previous avatar onto this one, same size" => {
            "Recolocar: lleva el drapeado del avatar anterior a este, con la misma talla"
        }
        "Auto fit: carry the drape to this avatar and resize the pieces to fit it" => {
            "Ajuste automático: lleva el drapeado a este avatar y ajusta el tamaño de las piezas"
        }
        "Python script: run a .py file on the open garment" => {
            "Guion de Python: ejecuta un archivo .py sobre la prenda abierta"
        }
        "Click a piece, on the board or on the cloth, where the trim goes · Esc cancels" => {
            "Haz clic en una pieza, en el tablero o en la tela, donde va el ribete · Esc cancela"
        }
        "Trim placed" => "Ribete colocado",
        "Trim cancelled" => "Ribete cancelado",
        "Click on a piece" => "Haz clic en una pieza",
        "Avatar added beside the current one · place it in Scene and props" => {
            "Avatar añadido junto al actual · colócalo en Escena y accesorios"
        }
        "Drag an edge of the garment: near an end it moves the corner, in between it bends · Esc ends" => {
            "Arrastra un borde de la prenda: cerca de un extremo mueve la esquina, en medio lo curva · Esc termina"
        }
        "Drag an edge of the garment to move it · Esc ends" => {
            "Arrastra un borde de la prenda para moverlo · Esc termina"
        }
        "Drag an edge of the garment along itself to lengthen or shorten it · Esc ends" => {
            "Arrastra un borde de la prenda a lo largo de sí mismo para alargarlo o acortarlo · Esc termina"
        }
        "Click points on a piece; Enter or a double click makes them an internal line · Esc ends" => {
            "Marca puntos en una pieza; Intro o doble clic los convierte en línea interna · Esc termina"
        }
        "Pattern reshaped from the 3D view" => "Patrón modificado desde la vista 3D",
        "Keep the line on one piece" => "Mantén la línea en una sola pieza",
        "A line needs two points" => "Una línea necesita dos puntos",
        "Internal line drawn on the piece" => "Línea interna dibujada en la pieza",
        "Avatar replaced · drape reset · Re-drape brings the drape from the previous avatar" => {
            "Avatar reemplazado · drapeado reiniciado · Recolocar trae el drapeado del avatar anterior"
        }
        "Open the new avatar first (File › Open › Avatar): the garment is carried over from the previous one" => {
            "Abre primero el avatar nuevo (Archivo › Abrir › Avatar): la prenda se trae desde el anterior"
        }
        "The garment changed since the avatar was replaced, so its earlier drape no longer fits it" => {
            "La prenda cambió desde que se reemplazó el avatar; su drapeado anterior ya no le corresponde"
        }
        "The avatar was deleted; open one to drape the garment on" => {
            "El avatar se borró; abre uno para drapear la prenda"
        }
        "Re-draped from the previous avatar, same size · simulate to settle" => {
            "Recolocada desde el avatar anterior, misma talla · simula para asentarla"
        }
        "Re-draped: the pieces already fit the new avatar · simulate to settle" => {
            "Recolocada: las piezas ya le quedan al avatar nuevo · simula para asentarla"
        }
        "Pieces resized for the new avatar:" => "Piezas ajustadas al avatar nuevo:",
        "simulate to settle" => "simula para asentarla",
        "Running…" => "Ejecutando…",
        "Script applied as one edit; Undo takes it back" => {
            "Guion aplicado como un solo cambio; Deshacer lo revierte"
        }
        "The saved garment was not applied" => "No se aplicó la prenda guardada",
        "The script ran and saved no change" => "El guion se ejecutó y no guardó cambios",
        "The script failed; see its output" => "El guion falló; mira su salida",
        "Python script" => "Guion de Python",
        "The script works on the open garment through the fashioncraft module: fashioncraft.garment() reads it, fashioncraft.save(garment) hands it back as one undoable edit. It runs with Python 3 on this computer." => {
            "El guion trabaja sobre la prenda abierta con el módulo fashioncraft: fashioncraft.garment() la lee y fashioncraft.save(garment) la devuelve como un solo cambio que se puede deshacer. Se ejecuta con Python 3 en este ordenador."
        }
        "Run" => "Ejecutar",
        "Choose another…" => "Elegir otro…",
        "Output" => "Salida",
        "Edit texture on the board: drag a piece's texture, set its size, turn and grain" => {
            "Editar textura en el tablero: arrastra la textura de una pieza; tamaño, giro e hilo"
        }
        "Edit texture on the cloth: drag a piece's texture in the 3D view" => {
            "Editar textura sobre la tela: arrastra la textura de una pieza en la vista 3D"
        }
        "Drag on a piece to move its texture · the window sets size, turn and grain" => {
            "Arrastra sobre una pieza para mover su textura · la ventana ajusta tamaño, giro e hilo"
        }
        "Texture moved" => "Textura movida",
        "Edit texture" => "Editar textura",
        "Select a piece, or drag on one, to move its texture" => {
            "Selecciona una pieza, o arrastra sobre una, para mover su textura"
        }
        "Texture position" => "Posición de la textura",
        "Grain of this piece" => "Hilo de esta pieza",
        "Turns the warp and weft of this piece, and its texture with them" => {
            "Gira la urdimbre y la trama de esta pieza, y su textura con ellas"
        }
        "Fabric texture" => "Textura del tejido",
        "This fabric has no texture image; add one in the Fabric tab" => {
            "Este tejido no tiene imagen de textura; añade una en la pestaña Tejido"
        }
        "Tear seam: open a stretch of the selected seam, as a rip" => {
            "Rasgar costura: abrir un tramo de la costura seleccionada, como un rasgado"
        }
        "Edit the tears of the selected seam" => "Editar los rasgados de la costura seleccionada",
        "Tears" => "Rasgados",
        "Open a stretch of this seam, as a rip" => "Abre un tramo de esta costura, como un rasgado",
        "Mend all" => "Coser todos",
        "Breaks at" => "Se rompe a",
        "The seam breaks where it is pulled harder than this while simulating" => {
            "La costura se rompe donde se tira de ella con más fuerza que esto al simular"
        }
        "Breaking strength: pull per centimetre of seam a stitch holds" => {
            "Resistencia a la rotura: tirón por centímetro de costura que aguanta una puntada"
        }
        "Seam broke:" => "Costura rota:",
        "stitch gave way" => "puntada cedió",
        "stitches gave way" => "puntadas cedieron",
        "Seam strength" => "Resistencia de costura",
        "Seam broke" => "Costura rota",
        "Fray edge" => "Deshilachar borde",
        "Fray edge: loose threads along the selected segment" => {
            "Deshilachar borde: hilos sueltos a lo largo del segmento seleccionado"
        }
        "Fray" => "Deshilachado",
        "Thread length" => "Largo de hilo",
        "Threads" => "Hilos",
        "Subdivide selected mesh" => "Subdividir malla seleccionada",
        "Subdivide the selected mesh: finer triangles there" => {
            "Subdividir la malla seleccionada: triángulos más finos ahí"
        }
        "Subdivide mesh" => "Subdividir malla",
        "Subdivide" => "Subdividir",
        "Remove subdivision" => "Quitar subdivisión",
        "Mesh the selected cloth finer: its triangles split in half, the rest of the piece stays as it is" => {
            "Mallar más fina la tela seleccionada: sus triángulos se parten por la mitad, el resto de la pieza queda igual"
        }
        "Mesh the selected pieces evenly again" => {
            "Volver a mallar uniformes las piezas seleccionadas"
        }
        "The selected pieces have no subdivided zones" => {
            "Las piezas seleccionadas no tienen zonas subdivididas"
        }
        "Select mesh with a brush" => "Seleccionar malla con pincel",
        "Mesh the selected pieces as quads along their grain" => {
            "Mallar las piezas seleccionadas en cuadrados a lo largo del hilo"
        }
        "Mesh the selected pieces as free triangles" => {
            "Mallar las piezas seleccionadas en triángulos libres"
        }
        "Meshed as quads along the grain" => "Mallado en cuadrados a lo largo del hilo",
        "Meshed as triangles" => "Mallado en triángulos",
        "A fabric's look from a texture set" => {
            "La apariencia de una tela desde un set de texturas"
        }
        "Texture set › Import › From a folder: Substance's exported maps" => {
            "Set de texturas › Importar › Desde una carpeta: los mapas exportados de Substance"
        }
        "Render › Photoreal render: it refines while you keep working" => {
            "Render › Render fotorrealista: se afina mientras sigues trabajando"
        }
        "A closer look" => "Más de cerca",
        "Depth of field: pick the point in focus on the image" => {
            "Profundidad de campo: elige en la imagen el punto enfocado"
        }
        "Light from an HDR environment" => "Luz de un entorno HDR",
        "Photoreal render…" => "Render fotorrealista…",
        "Photoreal render" => "Render fotorrealista",
        "Photoreal render: a path-traced image of the 3D view" => {
            "Render fotorrealista: una imagen trazada por rayos de la vista 3D"
        }
        "Photoreal render: the image refines while you keep working" => {
            "Render fotorrealista: la imagen se afina mientras sigues trabajando"
        }
        "Image saved:" => "Imagen guardada:",
        "Preparing the scene…" => "Preparando la escena…",
        "samples" => "muestras",
        "Save image…" => "Guardar imagen…",
        "Write the image as a PNG at the size chosen below" => {
            "Escribe la imagen como PNG al tamaño elegido abajo"
        }
        "Update scene" => "Actualizar escena",
        "Take the 3D view again: camera, cloth and look" => {
            "Vuelve a tomar la vista 3D: cámara, tela y apariencia"
        }
        "Follow the 3D view" => "Seguir la vista 3D",
        "Start over whenever the camera, the cloth or the look change" => {
            "Empieza de nuevo cuando cambian la cámara, la tela o la apariencia"
        }
        "Presets" => "Predefinidos",
        "As the 3D view" => "Como la vista 3D",
        "Samples" => "Muestras",
        "Rays per pixel to stop at: more is smoother and slower" => {
            "Rayos por píxel en los que parar: más es más suave y más lento"
        }
        "Bounces" => "Rebotes",
        "How many times light may bounce between surfaces" => {
            "Cuántas veces puede rebotar la luz entre superficies"
        }
        "Exposure" => "Exposición",
        "Depth of field" => "Profundidad de campo",
        "Radius of the lens's opening: wider blurs more" => {
            "Radio de la apertura de la lente: más abierta desenfoca más"
        }
        "Focus distance" => "Distancia de enfoque",
        "Pick on the image" => "Elegir en la imagen",
        "Click the image where it should be sharp" => {
            "Haz clic en la imagen donde debe verse nítida"
        }
        "Studio" => "Estudio",
        "HDR image…" => "Imagen HDR…",
        "Light the scene with an equirectangular HDR image (.hdr)" => {
            "Ilumina la escena con una imagen HDR equirectangular (.hdr)"
        }
        "Environment strength" => "Intensidad del entorno",
        "Environment turn" => "Giro del entorno",
        "Show it behind the scene" => "Mostrarlo detrás de la escena",
        "Lights" => "Luces",
        "Key light" => "Luz principal",
        "The 3D view's own key light, with its direction and strength" => {
            "La luz principal de la propia vista 3D, con su dirección e intensidad"
        }
        "High-quality 3D view: draw at twice the resolution" => {
            "Vista 3D de alta calidad: dibujar al doble de resolución"
        }
        "High-quality 3D view: drawn at twice the resolution" => {
            "Vista 3D de alta calidad: dibujada al doble de resolución"
        }
        "Standard 3D view" => "Vista 3D estándar",
        "Superimpose side: lay the selected piece flat beside the piece it is sewn to" => {
            "Superponer al lado: colocar la pieza seleccionada plana junto a la pieza a la que está cosida"
        }
        "Select one piece sewn to another" => "Selecciona una pieza cosida a otra",
        "Delete the avatar: the garment hangs on its own" => {
            "Borrar el avatar: la prenda queda sola"
        }
        "There is no avatar: import one first (File › Import)" => {
            "No hay avatar: primero importa uno (Archivo › Importar)"
        }
        "There is no avatar to delete" => "No hay avatar que borrar",
        "Avatar deleted · the cloth hangs on its own; import an avatar to bring one back" => {
            "Avatar borrado · la tela queda sola; importa un avatar para recuperarlo"
        }
        "Superimpose side works on a piece sewn to another piece" => {
            "Superponer al lado funciona con una pieza cosida a otra"
        }
        "Piece laid beside the piece it is sewn to · simulate to settle" => {
            "Pieza colocada junto a la pieza a la que está cosida · simula para asentar"
        }
        "Select mesh with a box" => "Seleccionar malla con recuadro",
        "Select mesh with a lasso" => "Seleccionar malla con lazo",
        "Select cloth in the 3D view · Shift adds, Cmd/Ctrl takes away · Esc ends" => {
            "Selecciona tela en la vista 3D · Mayús añade, Cmd/Ctrl quita · Esc termina"
        }
        "Select mesh" => "Seleccionar malla",
        "Brush size" => "Tamaño del pincel",
        "[ and ] make it smaller and larger" => "[ y ] lo achican y agrandan",
        "points selected" => "puntos seleccionados",
        "Freeze in place" => "Congelar en su sitio",
        "Hold the selected points where they are: they are pinned" => {
            "Sujeta los puntos seleccionados donde están: quedan con alfileres"
        }
        "Brush" => "Pincel",
        "Release" => "Soltar",
        "Let the selected points move again" => {
            "Deja que los puntos seleccionados vuelvan a moverse"
        }
        "Select frozen" => "Seleccionar lo congelado",
        "Trace the selected closed internal shape as a new piece" => {
            "Trazar la forma interna cerrada seleccionada como pieza nueva"
        }
        "Cut and extend: prolong the selected line to the outline and add a point there" => {
            "Cortar y extender: prolongar la línea seleccionada hasta el contorno y añadir un punto allí"
        }
        "Select a closed internal shape on the board first" => {
            "Primero selecciona en el tablero una forma interna cerrada"
        }
        "Select an open internal line on the board first" => {
            "Primero selecciona en el tablero una línea interna abierta"
        }
        "Shape traced as a new piece of the same fabric" => {
            "Forma trazada como pieza nueva del mismo tejido"
        }
        "Mend" => "Coser",
        "Sew this stretch again" => "Volver a coser este tramo",
        "Piping along the selected seam or segment" => {
            "Vivo a lo largo de la costura o el segmento seleccionado"
        }
        "Select a seam or a segment first" => "Primero selecciona una costura o un segmento",
        "Steam brush: shrink or stretch the cloth where you paint it" => {
            "Pincel de vapor: encoge o estira la tela donde pintas"
        }
        "Brush steam onto a piece on the board, then simulate · right-drag pans" => {
            "Pinta vapor sobre una pieza en el tablero y simula · arrastre derecho para desplazar"
        }
        "Size" => "Tamaño",
        "Hardness" => "Dureza",
        "Brush radius" => "Radio del pincel",
        "Share of the brush at full strength; the rest eases off" => {
            "Parte del pincel a plena fuerza; el resto se suaviza"
        }
        "Shrinkage" => "Encogimiento",
        "Size the cloth takes under the steam: below 100 % it shrinks, above it stretches" => {
            "Tamaño que toma la tela bajo el vapor: por debajo de 100 % encoge, por encima estira"
        }
        "Remove steam on the selected piece" => "Quitar el vapor de la pieza seleccionada",
        "Remove all steam" => "Quitar todo el vapor",
        "Steam removed · simulate to settle" => "Vapor quitado · simula para asentar",
        "Steamed · simulate to see the cloth take its new size" => {
            "Vapor aplicado · simula para ver la tela con su nuevo tamaño"
        }
        "Puckering along the selected seam or segment" => {
            "Fruncido a lo largo de la costura o el segmento seleccionado"
        }
        "Draw this line in a little, as a tight seam does, so the cloth beside it puckers" => {
            "Encoge un poco esta línea, como una costura tirante, para que la tela de al lado se frunza"
        }
        "Select a seam, a segment or an internal line first" => {
            "Primero selecciona una costura, un segmento o una línea interna"
        }
        "Pleat sewing: tack the selected set of pleats shut at their segment" => {
            "Coser pliegues: cerrar con puntadas los pliegues seleccionados en su segmento"
        }
        "Select a line of a set of pleats on the board first" => {
            "Primero selecciona en el tablero una línea de un juego de pliegues"
        }
        "Pleats tacked shut at their segment" => "Pliegues cerrados con puntadas en su segmento",
        "Click on the cloth" => "Haz clic sobre la tela",
        "Pieces laid out as on the board, in front of the avatar · Reset 3D arrangement puts them back" => {
            "Piezas colocadas como en el tablero, delante del avatar · Restablecer colocación 3D las devuelve"
        }
        "Pressure on the body · tension × curvature" => {
            "Presión sobre el cuerpo · tensión × curvatura"
        }
        "Active" => "Activa",
        "An inactive seam stays in the document but is not sewn" => {
            "Una costura inactiva sigue en el documento pero no se cose"
        }
        "seams selected" => "costuras seleccionadas",
        "Switch off" => "Desactivar",
        "Switch on" => "Activar",
        "Delete them" => "Borrarlas",
        "Delete every seam in one step; Ctrl+Z brings them back" => {
            "Borra todas las costuras en un paso; Ctrl+Z las recupera"
        }
        "Clear selection" => "Quitar la selección",
        "off" => "desactivada",
        "Seams deleted · Ctrl+Z to undo" => "Costuras borradas · Ctrl+Z para deshacer",
        "Turn one side of the line in 3D to the fold angle (90° without a fold), so the simulation starts folded" => {
            "Gira en 3D un lado de la línea hasta el ángulo del doblez (90° si no tiene), para que la simulación empiece doblada"
        }
        "Fold the other side of the line instead" => "Doblar el otro lado de la línea",
        "Select an internal line on the board first" => {
            "Primero selecciona una línea interna en el tablero"
        }
        "Release the pins on that side before folding it" => {
            "Quita los alfileres de ese lado antes de doblarlo"
        }
        "One pleat along the selected segment" => "Un pliegue a lo largo del segmento seleccionado",
        "Select the segment the pleats start from (a waist, a yoke) on the board" => {
            "Selecciona en el tablero el segmento del que salen los pliegues (una cintura, un canesú)"
        }
        "Number of pleats" => "Número de pliegues",
        "Depth" => "Profundidad",
        "Knife pleats take up twice their depth of fabric; box and inverted box pleats take up four times their depth" => {
            "Los pliegues planos recogen el doble de su profundidad de tela; los encontrados y encontrados invertidos, cuatro veces"
        }
        "Kind" => "Tipo",
        "Knife" => "Plano",
        "Box pleat" => "Encontrado",
        "Inverted box" => "Encontrado invertido",
        "Close each pleat at the segment" => "Cerrar cada pliegue en el segmento",
        "Lay pleats" => "Crear pliegues",
        "Lay the pleats and close the window" => "Crear los pliegues y cerrar la ventana",
        "pleats laid · simulate to fold them" => "pliegues creados · simula para plegarlos",
        "Free sewing: sew parts of segments" => "Costura libre: coser partes de segmentos",
        "M:N segment sewing: several segments per side" => {
            "Costura M:N por segmento: varios segmentos por lado"
        }
        "M:N free sewing: several parts of segments per side" => {
            "Costura M:N libre: varias partes de segmentos por lado"
        }
        "Projection" => "Proyección",
        "Perspective" => "Perspectiva",
        "Orthographic" => "Ortográfica",
        "Distance" => "Distancia",
        "Tilt" => "Inclinación",
        "Measure along the body" => "Medir a lo largo del cuerpo",
        "Measure a height on the body" => "Medir una altura en el cuerpo",
        "Measure around the body" => "Medir el contorno del cuerpo",
        "Measure along the garment" => "Medir a lo largo de la prenda",
        "Measure around the garment" => "Medir el contorno de la prenda",
        "Reload textures and graphics from their files" => {
            "Volver a cargar texturas y gráficos desde sus archivos"
        }
        "Textures and graphics reloaded from their files" => {
            "Texturas y gráficos cargados de nuevo desde sus archivos"
        }
        "Save the posed avatar as OBJ…" => "Guardar el avatar con su pose como OBJ…",
        "User manual (web)" => "Manual de usuario (web)",
        "What's new (web)" => "Novedades (web)",
        "There is no avatar to save" => "No hay avatar que guardar",
        "Show piece names in 3D" => "Mostrar nombres de pieza en 3D",
        "Tape along the selected line" => "Cinta a lo largo de la línea seleccionada",
        "Sew matching segments automatically" => "Coser automáticamente los segmentos que casan",
        "Nothing to sew: no unsewn segments of equal length face each other around the body (lay the pieces around it first)" => {
            "Nada que coser: ningún par de segmentos sin coser de igual longitud se enfrenta alrededor del cuerpo (coloca antes las piezas a su alrededor)"
        }
        "Tape along both sides of the selected seam" => {
            "Cinta a los dos lados de la costura seleccionada"
        }
        "Topstitch along both sides of the selected seam" => {
            "Pespunte a los dos lados de la costura seleccionada"
        }
        "Topstitch along the selected internal line" => {
            "Pespunte a lo largo de la línea interna seleccionada"
        }
        "Select a seam (or a sewn segment) first" => {
            "Selecciona antes una costura (o un segmento cosido)"
        }
        "This seam joins parts of segments only; split them at the seam's ends first" => {
            "Esta costura solo une partes de segmentos; pártelos antes en los extremos de la costura"
        }
        "This line is taped already" => "Esta línea ya tiene cinta",
        "Select an internal line first" => "Selecciona antes una línea interna",
        "Select an internal line to stitch along (for a segment, use Segment topstitch)" => {
            "Selecciona una línea interna para pespuntear (para un segmento, usa Pespunte por segmento)"
        }
        "Round the selected points into a smooth curve" => {
            "Redondear los puntos seleccionados en una curva suave"
        }
        "Add a point at the middle of the selected segment" => {
            "Añadir un punto en el centro del segmento seleccionado"
        }
        "Select a segment or an internal line first" => {
            "Selecciona antes un segmento o una línea interna"
        }
        "The selected segment has no length" => "El segmento seleccionado no tiene longitud",
        "Select outline points on the board first (Points mode)" => {
            "Selecciona antes puntos del contorno en el tablero (modo Puntos)"
        }
        "Click two points on the body · Esc stops measuring" => {
            "Haz clic en dos puntos del cuerpo · Esc deja de medir"
        }
        "Click a point on the body · Esc stops measuring" => {
            "Haz clic en un punto del cuerpo · Esc deja de medir"
        }
        "Click the body where to measure around it · Esc stops measuring" => {
            "Haz clic en el cuerpo donde medir su contorno · Esc deja de medir"
        }
        "Click two points on the garment · Esc stops measuring" => {
            "Haz clic en dos puntos de la prenda · Esc deja de medir"
        }
        "Click the garment where to measure around it · Esc stops measuring" => {
            "Haz clic en la prenda donde medir su contorno · Esc deja de medir"
        }
        "Measuring stopped" => "Medición terminada",
        "Stop measuring" => "Dejar de medir",
        "Along the body" => "A lo largo del cuerpo",
        "Height above the floor" => "Altura sobre el suelo",
        "Around the body" => "Contorno del cuerpo",
        "Along the garment" => "A lo largo de la prenda",
        "Around the garment" => "Contorno de la prenda",
        "Across the garment (it does not close here)" => {
            "A través de la prenda (aquí no se cierra)"
        }
        "Import a point cache…" => "Importar una caché de puntos…",
        "Add a spiral at the board centre" => "Añadir una espiral en el centro del tablero",
        "Add an internal rectangle to the selected piece" => {
            "Añadir un rectángulo interno a la pieza seleccionada"
        }
        "Add an internal ellipse to the selected piece" => {
            "Añadir una elipse interna a la pieza seleccionada"
        }
        "Check sewing lengths" => "Comprobar las longitudes de costura",
        "Zipper along the selected segment" => "Cremallera a lo largo del segmento seleccionado",
        "Topstitch along the selected segment" => "Pespunte a lo largo del segmento seleccionado",
        "Smart guides on the board" => "Guías inteligentes en el tablero",
        "Snap to the board grid" => "Ajustar a la rejilla del tablero",
        "Snap to pattern points and lines" => "Ajustar a los puntos y líneas del patrón",
        "Simulation properties" => "Propiedades de la simulación",
        "Snap to pattern points, segment midpoints and lines" => {
            "Ajustar a los puntos del patrón, a los puntos medios de los segmentos y a las líneas"
        }
        "Select an outline segment first" => "Selecciona antes un segmento del contorno",
        "The garment has no seams to check" => "La prenda no tiene costuras que comprobar",
        "Select a piece first" => "Selecciona antes una pieza",
        "The piece has no outline to draw in" => "La pieza no tiene contorno en el que dibujar",
        "The piece has no outline" => "La pieza no tiene contorno",
        "This segment is too short or too curved for a trim inside it" => {
            "Este segmento es demasiado corto o curvo para poner un adorno dentro"
        }
        "Stop the recording first" => "Detén antes la grabación",
        "There are no pins to attach; pin points with the Pin tool first" => {
            "No hay alfileres que sujetar; fija antes puntos con la herramienta Alfiler"
        }
        "Move joints" => "Mover articulaciones",
        "Drag the skeleton's joints to fit the body; Apply and restart uses them" => {
            "Arrastra las articulaciones del esqueleto para ajustarlo al cuerpo; Aplicar y reiniciar las usa"
        }
        "Put the avatar at rest to move its joints" => {
            "Pon el avatar en reposo para mover sus articulaciones"
        }
        "joint moved · Apply and restart to use the new skeleton" => {
            "articulación movida · Aplicar y reiniciar para usar el esqueleto nuevo"
        }
        "UV" => "UV",
        "UV editor" => "Editor UV",
        "Pack UV islands" => "Empaquetar islas UV",
        "Automatic UV layout" => "Distribución UV automática",
        "UV editor: lay out each piece's island in the texture square for exports and baking" => {
            "Editor UV: coloca la isla de cada pieza en el cuadrado de textura para exportar y hornear"
        }
        "Pack UV islands: fit every piece into the texture square without overlap" => {
            "Empaquetar islas UV: encaja todas las piezas en el cuadrado de textura sin solaparse"
        }
        "Automatic UV layout: forget the edited island placements" => {
            "Distribución UV automática: olvida las posiciones editadas de las islas"
        }
        "UV editor: drag islands to move, corners to scale, the round handle to turn" => {
            "Editor UV: arrastra las islas para moverlas, las esquinas para escalar y el tirador redondo para girar"
        }
        "UV islands packed" => "Islas UV empaquetadas",
        "The UV layout is automatic already" => "La distribución UV ya es automática",
        "UV layout back to automatic" => "Distribución UV de nuevo automática",
        "Pack" => "Empaquetar",
        "Fit every island into the square without overlap, a margin apart" => {
            "Encaja todas las islas en el cuadrado sin solaparse, separadas por el margen"
        }
        "Margin" => "Margen",
        "Allow quarter turns" => "Permitir giros de 90°",
        "Keep relative sizes" => "Mantener tamaños relativos",
        "Automatic layout" => "Distribución automática",
        "Forget the edited placements and lay the islands out automatically" => {
            "Olvida las posiciones editadas y distribuye las islas automáticamente"
        }
        "Fit view" => "Encuadrar",
        "Texture units per metre of material" => "Unidades de textura por metro de tela",
        "Click an island to select it; Shift adds to the selection" => {
            "Haz clic en una isla para seleccionarla; Mayús añade a la selección"
        }
        "automatic layout" => "distribución automática",
        "overlapping" => "solapadas",
        "outside the square" => "fuera del cuadrado",
        "px/cm at 2048 px" => "px/cm a 2048 px",
        "Move UV islands" => "Mover islas UV",
        "Scale UV islands" => "Escalar islas UV",
        "Turn UV islands" => "Girar islas UV",
        "Edit UV island" => "Editar isla UV",
        "Measure fabric…" => "Medir tejido…",
        "Measure fabric" => "Medir tejido",
        "Measure fabric: fit a fabric to a workshop's tests of a real one" => {
            "Medir tejido: ajusta un tejido a los ensayos de taller de uno real"
        }
        "Measured fabric" => "Tejido medido",
        "Type the workshop's readings, then Fit fabric" => {
            "Escribe las lecturas del taller y luego Ajustar tejido"
        }
        "Select a piece to cut from this fabric" => {
            "Selecciona una pieza para cortarla de este tejido"
        }
        "Measured fabric applied · simulate to see it drape" => {
            "Tejido medido aplicado · simula para ver cómo cae"
        }
        "Measure a sample of your fabric with simple tools, type the readings and FashionCraft fits a fabric whose virtual tests give the same readings." => {
            "Mide una muestra de tu tejido con herramientas sencillas, escribe las lecturas y FashionCraft ajusta un tejido cuyos ensayos virtuales dan las mismas lecturas."
        }
        "Measuring procedure" => "Procedimiento de medida",
        "Weight and thickness" => "Peso y espesor",
        "Weigh a 10 × 10 cm square: its grams × 100 are its g/m²." => {
            "Pesa un cuadrado de 10 × 10 cm: sus gramos × 100 son sus g/m²."
        }
        "Strip test with weights" => "Ensayo de tira con pesas",
        "Strip width" => "Ancho de la tira",
        "Length between clamps" => "Largo entre pinzas",
        "Distance between marks" => "Distancia entre marcas",
        "Ruler resolution" => "Resolución de la regla",
        "Bias" => "Bies",
        "Load: the bottom clamp and everything hanging from it. Length: between the two marks, at the centre of the strip, after a minute." => {
            "Carga: la pinza de abajo y todo lo que cuelga de ella. Largo: entre las dos marcas, en el centro de la tira, pasado un minuto."
        }
        "Hanging load" => "Carga colgada",
        "Length between marks" => "Largo entre marcas",
        "Remove reading" => "Quitar lectura",
        "Add reading" => "Añadir lectura",
        "Cantilever at 41.5°" => "Voladizo a 41,5°",
        "Overhang when the tip touches the 41.5° line: the mean of four readings, both ends, face up and face down." => {
            "Voladizo cuando la punta toca la línea de 41,5°: la media de cuatro lecturas, por ambos extremos, con el derecho y el revés arriba."
        }
        "Warp overhang" => "Voladizo de urdimbre",
        "Weft overhang" => "Voladizo de trama",
        "Friction (optional)" => "Fricción (opcional)",
        "Slide angle" => "Ángulo de deslizamiento",
        "Fit fabric" => "Ajustar tejido",
        "Run the virtual tests and search the fabric that matches the readings" => {
            "Ejecuta los ensayos virtuales y busca el tejido que da las lecturas"
        }
        "Example readings" => "Lecturas de ejemplo",
        "Fill in readings of a light cotton poplin to try the window" => {
            "Rellena lecturas de una popelina de algodón ligera para probar la ventana"
        }
        "Starting…" => "Empezando…",
        "Save to library" => "Guardar en la biblioteca",
        "Apply to selected piece" => "Aplicar a la pieza seleccionada",
        "Use friction in simulation" => "Usar la fricción en la simulación",
        "Cotton poplin (example)" => "Popelina de algodón (ejemplo)",
        "Fabric saved to the library:" => "Tejido guardado en la biblioteca:",
        "Simulation friction set to" => "Fricción de la simulación puesta en",
        "Fabric fitted · compare the readings, then save or apply it" => {
            "Tejido ajustado · compara las lecturas y luego guárdalo o aplícalo"
        }
        "Fitting the warp strip…" => "Ajustando la tira de urdimbre…",
        "Fitting the weft strip…" => "Ajustando la tira de trama…",
        "Fitting the bias strip…" => "Ajustando la tira al bies…",
        "Fitting the weft cantilever…" => "Ajustando el voladizo de trama…",
        "Fitting the warp cantilever…" => "Ajustando el voladizo de urdimbre…",
        "Running every test with the fitted fabric…" => {
            "Repitiendo cada ensayo con el tejido ajustado…"
        }
        "Fitted fabric" => "Tejido ajustado",
        "The readings changed: fit again before saving" => {
            "Las lecturas cambiaron: ajusta de nuevo antes de guardar"
        }
        "Warp stiffness" => "Rigidez de urdimbre",
        "Weft stiffness" => "Rigidez de trama",
        "at 5 N / 5 cm" => "con 5 N / 5 cm",
        "Readings and virtual tests" => "Lecturas y ensayos virtuales",
        "Test" => "Ensayo",
        "Measured" => "Medido",
        "Simulated" => "Simulado",
        "Cantilever" => "Voladizo",
        "virtual tests solved" => "ensayos virtuales resueltos",
        "Name the fabric first" => "Ponle antes un nombre al tejido",
        "Cancelled" => "Cancelado",
        "A virtual test did not settle" => "Un ensayo virtual no llegó al equilibrio",
        "A virtual strip did not reach its load" => "Una tira virtual no llegó a su carga",
        "A search did not bracket its target" => "Una búsqueda no encerró su objetivo",
        "A search did not converge" => "Una búsqueda no convergió",
        "No measured fabrics in this folder yet: make one with Materials › Measure fabric…" => {
            "Aún no hay tejidos medidos en esta carpeta: crea uno con Materiales › Medir tejido…"
        }
        "Apply to piece" => "Aplicar a la pieza",
        "Cut the selected piece from this fabric" => "Corta la pieza seleccionada de este tejido",
        "Area weight must be between 5 and 3000 g/m²" => {
            "El gramaje debe estar entre 5 y 3000 g/m²"
        }
        "Thickness must be between 0.01 and 10 mm" => "El espesor debe estar entre 0,01 y 10 mm",
        "Strip width must be between 10 and 200 mm" => {
            "El ancho de la tira debe estar entre 10 y 200 mm"
        }
        "Gauge length must be between 20 and 800 mm" => {
            "La distancia entre marcas debe estar entre 20 y 800 mm"
        }
        "Free strip length must be at least the gauge length plus 20 mm, at most 1000 mm" => {
            "El largo libre de la tira debe ser al menos la distancia entre marcas más 20 mm, y como mucho 1000 mm"
        }
        "Ruler resolution must be between 0.01 and 5 mm" => {
            "La resolución de la regla debe estar entre 0,01 y 5 mm"
        }
        "Each load must be between 1 g and 50 kg" => "Cada carga debe estar entre 1 g y 50 kg",
        "Each reading must be longer than the gauge length: the strip stretches" => {
            "Cada lectura debe ser mayor que la distancia entre marcas: la tira se estira"
        }
        "A reading is more than three times the gauge length" => {
            "Una lectura pasa de tres veces la distancia entre marcas"
        }
        "Measure at least the warp or the weft strip" => {
            "Mide al menos la tira de urdimbre o la de trama"
        }
        "Cantilever overhang must be between 5 and 1000 mm" => {
            "El voladizo debe estar entre 5 y 1000 mm"
        }
        "Slide angle must be between 1 and 56°" => {
            "El ángulo de deslizamiento debe estar entre 1 y 56°"
        }
        "Garments" => "Prendas",
        "Avatars" => "Avatares",
        "Images" => "Imágenes",
        "Add to piece" => "Añadir a la pieza",
        "Cutting" => "Corte",
        "Grain lines" => "Líneas de hilo",
        "Draws each piece's grain line with arrows at both ends, turned with the piece" => {
            "Dibuja la línea de hilo de cada pieza con flechas en los dos extremos, girada con la pieza"
        }
        "Cutting data" => "Datos de corte",
        "on the fold" => "al doblez",
        "On the fold" => "Al doblez",
        "Not on the fold" => "Sin doblez",
        "Cut" => "Cortar",
        "as drawn" => "como está",
        "mirrored" => "en espejo",
        "missing" => "no existe",
        "Category" => "Categoría",
        "Notes for the cutter" => "Notas para el cortador",
        "Cut on the fold along" => "Cortar al doblez por",
        "Back to the piece's cutting data" => "Volver a los datos de corte de la pieza",
        "How many to cut as drawn, and how many mirrored (the other half of a left/right pair)" => {
            "Cuántas cortar como están y cuántas en espejo (la otra mitad de un par izquierda/derecha)"
        }
        "The straight boundary the piece is laid on the fold along; the DXF export writes it as the mirror line. The piece stays drawn as a half." => {
            "El borde recto que se apoya en el doblez de la tela; la exportación DXF lo escribe como línea de espejo. La pieza sigue dibujada como una mitad."
        }
        "What the piece is cut from in the cutting room: shell, lining, interfacing…" => {
            "De qué se corta la pieza en el taller de corte: tela exterior, forro, entretela…"
        }
        "Cutting data never changes the drape. The DXF-AAMA/ASTM export and the 1:1 print use it." => {
            "Los datos de corte nunca cambian la caída. Los usan la exportación DXF-AAMA/ASTM y la impresión 1:1."
        }
        "As drawn, and mirrored (the file's Quantity: R,L). Each piece starts from its cutting data; a change here is for this export only." => {
            "Como están y en espejo (el Quantity: R,L del archivo). Cada pieza parte de sus datos de corte; un cambio aquí vale solo para esta exportación."
        }
        "Each piece is a block with its cut and sew lines, notches, grain line, fold line, buttons as drill holes, name, size, quantity, category and notes. Curves are written as points within 0.25 mm. A graded garment goes out in its base size, with its grade rules in a .rul file beside the DXF." => {
            "Cada pieza es un bloque con su línea de corte y de costura, piquetes, línea de hilo, línea de doblez, botones como taladros, nombre, talla, cantidad, categoría y notas. Las curvas se escriben como puntos a menos de 0,25 mm. Una prenda escalada sale en su talla base, con sus reglas de escalado en un archivo .rul junto al DXF."
        }
        "Fit a fabric to a workshop's tests of your own" => {
            "Ajusta un tejido a los ensayos de taller del tuyo"
        }
        "2D board" => "Tablero 2D",
        "3D view" => "Vista 3D",
        "Command palette" => "Paleta de comandos",
        "Quick actions" => "Acciones rápidas",
        "Rotate 2D view -15°" => "Girar vista 2D -15°",
        "Rotate 2D view +15°" => "Girar vista 2D +15°",
        "Reset 2D view" => "Restablecer vista 2D",
        "Nudge selected points 1 mm" => "Mover puntos seleccionados 1 mm",
        "Nudge selected points 10 mm" => "Mover puntos seleccionados 10 mm",
        "Undo last polygon point" => "Deshacer último punto del polígono",
        "Close polygon or finish internal line" => "Cerrar polígono o terminar línea interna",
        "Flip sewing direction" => "Invertir sentido de costura",
        "Toggle seam easing" => "Activar o quitar embebido de costura",
        "Create seam" => "Crear costura",
        "Apply chained seam" => "Aplicar costura encadenada",
        "Switch to Move 3D" => "Cambiar a Mover en 3D",
        "Switch to Rotate 3D" => "Cambiar a Girar en 3D",
        "Smaller 3D selection brush" => "Reducir pincel de selección 3D",
        "Larger 3D selection brush" => "Ampliar pincel de selección 3D",
        "Body comfort (X-ray)" => "Vista de confort (Rayos-X)",
        "Body comfort (X-ray): contact pressure on the avatar" => {
            "Vista de confort (Rayos-X): presión de contacto sobre el avatar"
        }
        "Body comfort" => "Confort corporal",
        "Body comfort (X-ray) · Alt+8" => "Confort corporal (Rayos-X) · Alt+8",
        "X-ray comfort" => "Rayos-X confort",
        "Body comfort view · pressure on the avatar as a thermal map, the garment as an X-ray wireframe · Alt+8" => {
            "Vista de confort corporal · presión sobre el avatar en mapa térmico, prenda en malla rayos-X · Alt+8"
        }
        "Pressure the garment puts on the avatar, from the solver's contact forces, with the garment drawn as an X-ray wireframe" => {
            "Presión que ejerce la prenda sobre el avatar, según las fuerzas de contacto del solver, con la prenda dibujada en malla rayos-X"
        }
        "X-ray wireframe opacity" => "Opacidad de malla rayos-X",
        "Construction lines" => "Líneas de construcción",
        "Seams, elastic and tape lines and free edges drawn over the X-ray garment" => {
            "Costuras, líneas de elástico o cinta y bordes libres sobre la prenda en rayos-X"
        }
        "Max scale" => "Escala máxima",
        "Pressure at the last colour of the map" => "Presión en el último color del mapa",
        "Zone weighting" => "Ponderación por zona",
        "Hotspot ratios against each body zone's comfort limit instead of 2 kPa everywhere" => {
            "Relaciones de puntos críticos frente al límite de confort de cada zona corporal en lugar de 2 kPa en todas"
        }
        "Smoothing EMA α" => "Suavizado EMA α",
        "Share of each completed step in the shown pressure; 1 shows every step as it is" => {
            "Peso de cada paso completado en la presión mostrada; 1 muestra cada paso tal cual"
        }
        "Pressure on the body (kPa)" => "Presión sobre el cuerpo (kPa)",
        "Model estimate from the contact barrier, not a measured interface pressure; zone limits are design defaults." => {
            "Estimación del modelo a partir de la barrera de contacto, no una presión de interfaz medida; los límites por zona son valores de diseño predeterminados."
        }
        "Show the avatar and the garment to measure pressure on the body" => {
            "Muestra el avatar y la prenda para medir la presión sobre el cuerpo"
        }
        "No pressure on the body" => "Sin presión sobre el cuerpo",
        "No contact" => "Sin contacto",
        "Contact" => "Contacto",
        "Hotspots" => "Puntos críticos",
        "Peak (95th percentile)" => "Pico (percentil 95)",
        "Worst zone" => "Peor zona",
        "body contacts" => "contactos corporales",
        "fabric membrane" => "membrana de tejido",
        "seam, elastic and edge lines" => "costuras, elásticos y bordes",
        "limit" => "límite",
        "over limit" => "sobre el límite",
        "comfortable" => "cómodo",
        "tight" => "ajustado",
        "pinching" => "oprime",
        "Neck & clavicle" => "Cuello y clavícula",
        "Axilla" => "Axila",
        "Anterior groin & inseam" => "Ingle anterior y entrepierna",
        "Bust / chest" => "Busto / pecho",
        "Waistline" => "Cintura",
        "Iliac crest / hip" => "Cresta ilíaca / cadera",
        "Upper thigh" => "Muslo superior",
        "Glute" => "Glúteo",
        "Other" => "Otra zona",
        "Elastic / line" => "Elástico / línea",
        "Trim / zipper" => "Avío / cremallera",
        "Strap / edge" => "Tirante / borde",
        "Fabric membrane" => "Membrana de tejido",
        "No garment feature" => "Sin elemento de prenda",
        "Discomfort-weighted load Σ max(0, P − limit)·A" => {
            "Carga ponderada por incomodidad Σ max(0, P − límite)·A"
        }
        "Normal load Σ P·A (nothing over a limit)" => {
            "Carga normal Σ P·A (nada supera un límite)"
        }
        _ => return None,
    })
}

/// The Spanish of the dock, the welcome card, the numeric pill, the simulation states and the
/// other labels of the UX preview.
fn ux_spanish(text: &str) -> Option<&'static str> {
    Some(match text {
        "Preferences" => "Preferencias",
        "Appearance" => "Apariencia",
        "Theme" => "Tema",
        "Light" => "Claro",
        "Dark" => "Oscuro",
        "Viewport appearance: use the gear above the 3D view. Pane sizes: drag a divider; double-click to reset." => {
            "Apariencia del visor: usa el engranaje sobre la vista 3D. Tamaño de los paneles: arrastra un divisor; doble clic para restablecer."
        }
        "Language of the menus and the tool rows of the views" => {
            "Idioma de los menús y de las filas de herramientas de las vistas"
        }
        "Compatible: the single keys garment designers know (S rectangle, H polygon, Cmd+K freeze…). FashionCraft classic: this editor's earlier keys (G, R, M, K, D)" => {
            "Compatible: las teclas sueltas que conocen los patronistas (S rectángulo, H polígono, Cmd+K congelar…). FashionCraft clásico: las teclas anteriores de este editor (G, R, M, K, D)"
        }
        "Snap step (mm)" => "Paso de imán (mm)",
        "Seam links enabled at startup" => "Enlaces de costura activos al iniciar",
        "Wireframe enabled at startup" => "Malla de alambre activa al iniciar",
        "Dock" => "Panel lateral",
        "Fold the dock to its icon rail when the 2D view gets narrow" => {
            "Plegar el panel lateral a su barra de iconos cuando la vista 2D se estrecha"
        }
        "Floating panel opacity" => "Opacidad de los paneles flotantes",
        "Simulation defaults for next launch" => "Valores de simulación para el próximo inicio",
        "Time step (s)" => "Paso de tiempo (s)",
        "Restore defaults" => "Restablecer valores",
        "Stored in the session folder as" => "Guardado en la carpeta de sesión como",
        "Drag to resize · double-click to reset" => {
            "Arrastra para redimensionar · doble clic para restablecer"
        }
        "Pose" => "Pose",
        "Close the flyout" => "Cerrar el desplegable",
        "Minimize to pill" => "Minimizar a píldora",
        "Re-pin · drop on dock" => "Volver a fijar · soltar en el panel",
        "Unpin · drag anywhere" => "Desfijar · arrastrar a cualquier lugar",
        "Keep docked" => "Mantener acoplado",
        "Show the dock" => "Mostrar el panel lateral",
        "Collapse the dock to the icon rail" => "Plegar el panel lateral a la barra de iconos",
        "Drop to dock" => "Soltar para acoplar",
        "Pinned" => "Fijado",
        "Floating" => "Flotante",
        "Re-pin" => "Volver a fijar",
        "Drag anywhere" => "Arrastrar a cualquier lugar",
        "Icon rail" => "Barra de iconos",
        "VIEWPORT DISPLAY" => "PANTALLA DEL VISOR",
        "Anti-aliasing" => "Suavizado de bordes",
        "Off" => "No",
        "Smooth silhouette edges; uses more graphics memory" => {
            "Suaviza los bordes de la silueta; usa más memoria gráfica"
        }
        "4× MSAA is unavailable on this adapter." => {
            "4× MSAA no está disponible en este adaptador."
        }
        "Background" => "Fondo",
        "Neutral" => "Neutro",
        "Top color" => "Color superior",
        "Background color" => "Color de fondo",
        "Bottom color" => "Color inferior",
        "Ground plane" => "Plano de suelo",
        "Ground color" => "Color del suelo",
        "Ground grid" => "Rejilla del suelo",
        "Soft contact-style preview under the model. Does not affect simulation." => {
            "Vista previa suave de contacto bajo el modelo. No afecta a la simulación."
        }
        "Turn on the ground plane first" => "Activa primero el plano de suelo",
        "Reset display" => "Restablecer pantalla",
        "vertices" => "vértices",
        "triangles" => "triángulos",
        "Run the solver's heavy passes on the graphics card" => {
            "Ejecutar las pasadas pesadas del solver en la tarjeta gráfica"
        }
        "No pieces yet" => "Aún no hay piezas",
        "point" => "punto",
        "Bézier handle" => "Asa Bézier",
        "Comfort hotspot" => "Hotspot de confort",
        "Industrial patterns: DXF-AAMA / ASTM export · 1:1 PDF and SVG print tiles" => {
            "Patrones industriales: exportación DXF-AAMA / ASTM · impresión 1:1 en PDF y SVG"
        }
        "Paste a key first" => "Pega primero una clave",
        "Turn on pausing first" => "Activa primero las pausas",
        "Only providers paid by API key have a spend cap" => {
            "Solo los proveedores de pago por clave API tienen tope de gasto"
        }
        "Write a message first" => "Escribe primero un mensaje",
        "Write a message or attach a file first" => {
            "Escribe un mensaje o adjunta un archivo primero"
        }
        "Nothing to undo" => "Nada que deshacer",
        "Nothing to redo" => "Nada que rehacer",
        "✓ Settled" => "✓ En reposo",
        "▶ Simulate changes" => "▶ Simular cambios",
        "At rest · the simulation carries on at the next change; click to pause" => {
            "En reposo · la simulación sigue con el próximo cambio; clic para pausar"
        }
        "The pattern changed since the last drape; simulate to update it" => {
            "El patrón cambió desde el último drapeado; simula para actualizarlo"
        }
        "Add or draft at least one piece to simulate" => {
            "Añade o traza al menos una pieza para simular"
        }
        "No pieces" => "Sin piezas",
        "Pattern edited" => "Patrón editado",
        "Settling…" => "Asentando…",
        "At rest" => "En reposo",
        "Paused" => "Pausado",
        "Pattern edited · press Space to simulate" => {
            "Patrón editado · pulsa Espacio para simular"
        }
        "A UI estimate from the cloth's settling speed, not a convergence proof" => {
            "Estimación de la interfaz a partir de la velocidad de asentamiento de la tela, no una prueba de convergencia"
        }
        "Actual physical time advanced per wall-clock second. Independent of render FPS." => {
            "Tiempo físico real avanzado por segundo de reloj. Independiente de los FPS de dibujo."
        }
        "Open the avatar's pose and measurements" => "Abrir la pose y las medidas del avatar",
        "Open the scene's objects" => "Abrir los objetos de la escena",
        "Choose or create avatar…" => "Elegir o crear avatar…",
        "Ready-made avatars, or a new one from measurements" => {
            "Avatares listos, o uno nuevo a partir de medidas"
        }
        "The dock folded itself to give the 2D view room; click to keep it open" => {
            "El panel lateral se plegó para dar espacio a la vista 2D; haz clic para mantenerlo abierto"
        }
        "Select a saved profile first" => "Selecciona primero un perfil guardado",
        "Type a new name (1–48 characters) first" => {
            "Escribe primero un nombre nuevo (1–48 caracteres)"
        }
        "Type a new name first; at most 32 profiles are kept" => {
            "Escribe primero un nombre nuevo; se guardan como máximo 32 perfiles"
        }
        "Workspace profiles" => "Perfiles del espacio de trabajo",
        "Layout, viewport, tool rail and overlay visibility. Garment and simulation settings stay unchanged." => {
            "Disposición, visor, barra de herramientas y superposiciones visibles. La prenda y la simulación no cambian."
        }
        "Reload saved profiles" => "Recargar los perfiles guardados",
        "The existing file is preserved. Fix it or move it aside, then retry." => {
            "El archivo existente se conserva. Corrígelo o apártalo y vuelve a intentarlo."
        }
        "Retry loading" => "Reintentar la carga",
        "Replace this saved profile with the current presentation:" => {
            "Sustituir este perfil guardado por la presentación actual:"
        }
        "Remove saved profile" => "Quitar el perfil guardado",
        "Confirm" => "Confirmar",
        "Cancel change" => "Cancelar el cambio",
        "No saved profiles yet" => "Aún no hay perfiles guardados",
        "Name for new or renamed profile" => "Nombre del perfil nuevo o renombrado",
        "Save current as new" => "Guardar el actual como nuevo",
        "Rename selected" => "Renombrar el seleccionado",
        "Duplicate selected" => "Duplicar el seleccionado",
        "Remove…" => "Quitar…",
        "Make the base size one of the sizes first" => {
            "Haz primero que la talla base sea una de las tallas"
        }
        "Type a name first" => "Escribe primero un nombre",
        "The base size is always shown" => "La talla base siempre se muestra",
        "Show this size first" => "Muestra primero esta talla",
        "The base size cannot be removed" => "La talla base no se puede quitar",
        "Select a point on the board and show a size other than the base" => {
            "Selecciona un punto en el tablero y muestra una talla distinta de la base"
        }
        "The last size has no next one to step from" => {
            "La última talla no tiene una siguiente desde la que escalonar"
        }
        "Select a boundary not yet in the measurement" => {
            "Selecciona un borde que aún no esté en la medida"
        }
        "Name the measurement and add at least one boundary" => {
            "Pon nombre a la medida y añade al menos un borde"
        }
        "Name it and choose two different points" => "Ponle nombre y elige dos puntos distintos",
        "Add a measurement first" => "Añade primero una medida",
        "Select cloth points first" => "Selecciona primero puntos de la tela",
        "Move the playhead onto a key first" => {
            "Lleva primero el cursor de reproducción a una clave"
        }
        "Stop recording first" => "Detén primero la grabación",
        "Turn on Retopology first" => "Activa primero la retopología",
        "Retopology keeps pieces apart" => "La retopología mantiene las piezas separadas",
        "Welded pieces share vertices: they stay in one object" => {
            "Las piezas soldadas comparten vértices: quedan en un solo objeto"
        }
        "Retopology already makes quads" => "La retopología ya genera cuadriláteros",
        "Select points in two or more groups, or focus a point for this alignment" => {
            "Selecciona puntos en dos o más grupos, o enfoca un punto para esta alineación"
        }
        "Select at least two pieces" => "Selecciona al menos dos piezas",
        "Select exactly one piece" => "Selecciona exactamente una pieza",
        "Select the pieces to align and a reference piece" => {
            "Selecciona las piezas a alinear y una pieza de referencia"
        }
        "Finish the current drag, text entry or dialog first" => {
            "Termina primero el arrastre, la escritura o el diálogo en curso"
        }
        "Draft base pattern" => "Trazar patrón base",
        "A T-shirt, skirt or trousers made to the avatar" => {
            "Camiseta, falda o pantalón a la medida del avatar"
        }
        "Ask Vicu" => "Pedir a Vicu",
        "Describe a garment or paste a photo" => "Describe una prenda o pega una foto",
        "Import DXF / SVG" => "Importar DXF / SVG",
        "Bring in pattern outlines at their real size" => {
            "Trae contornos de patrón a su tamaño real"
        }
        "Choose or create avatar" => "Elegir o crear avatar",
        "Ready-made bodies, or one from measurements" => {
            "Cuerpos listos, o uno a partir de medidas"
        }
        "Pick a start; everything can be undone." => "Elige un comienzo; todo se puede deshacer.",
        "Right-click for the skirt or the trousers" => "Clic derecho para la falda o el pantalón",
        "Or draw by hand:" => "O dibuja a mano:",
        "Pen" => "Pluma",
        "SVG…" => "SVG…",
        "Import an SVG pattern" => "Importar un patrón SVG",
        "Change" => "Cambiar",
        "stored target(s) ignored" => "objetivo(s) guardado(s) ignorado(s)",
        "Stored targets are ignored until corrected." => {
            "Los objetivos guardados se ignoran hasta que se corrijan."
        }
        "Nudge X" => "Desplazar X",
        "Nudge Y" => "Desplazar Y",
        "Type a length above zero and an angle" => {
            "Escribe una longitud mayor que cero y un ángulo"
        }
        "Type a width and a height of at least 1 mm" => {
            "Escribe un ancho y un alto de al menos 1 mm"
        }
        "Tab locks and moves on · Enter places · Esc cancels" => {
            "Tab fija y avanza · Enter coloca · Esc cancela"
        }
        "Time, length and frame" => "Tiempo, duración y fotograma",
        "+ Key" => "+ Clave",
        "A named marker at this time" => "Un marcador con nombre en este instante",
        "Clear wind and gravity keys" => "Borrar claves de viento y gravedad",
        "Clear fabric keys" => "Borrar claves de tela",
        "Pose, wind, gravity and fabric keys, and markers" => {
            "Claves de pose, viento, gravedad y tela, y marcadores"
        }
        "Refresh audit" => "Actualizar auditoría",
        "Run audit" => "Ejecutar auditoría",
        "Material rest lengths · not draped gaps or simulation stress." => {
            "Longitudes de reposo del material · no huecos drapeados ni tensión de simulación."
        }
        "Check authored sewing without changing the garment." => {
            "Revisa las costuras definidas sin cambiar la prenda."
        }
        "Out of date — refresh before inspecting seams." => {
            "Desactualizada: actualiza antes de inspeccionar costuras."
        }
        "Audit unavailable" => "Auditoría no disponible",
        "shared material endpoints" => "extremos de material compartidos",
        "Snapshot: no authored-sewing errors" => "Instantánea: sin errores de costura definida",
        "Snapshot: authored-sewing errors" => "Instantánea: errores de costura definida",
        "Positive B − A means extra material on side B. Easing may be intentional." => {
            "Un B − A positivo indica material de más en el lado B. El embebido puede ser intencionado."
        }
        "unresolved" => "sin resolver",
        "Easing" => "Embebido",
        "allowed" => "permitido",
        "not allowed" => "no permitido",
        "B direction" => "Dirección de B",
        "reversed" => "invertida",
        "forward" => "directa",
        "easing required" => "embebido necesario",
        "Inspect seam" => "Inspeccionar costura",
        "Open the existing sewing draft. The document changes only on Apply." => {
            "Abre el borrador de costura existente. El documento cambia solo al Aplicar."
        }
        "Several seams share this id: rename one first" => {
            "Varias costuras comparten este id: renombra una primero"
        }
        "Refresh the audit first" => "Actualiza primero la auditoría",
        "Sew these edges" => "Coser estos bordes",
        "Sew with easing" => "Coser con embebido",
        "Apply seam changes" => "Aplicar cambios de costura",
        "Apply with easing" => "Aplicar con embebido",
        "Add notch" => "Añadir piquete",
        "Apply allowance" => "Aplicar margen",
        "Apply construction" => "Aplicar construcción",
        "Apply dart" => "Aplicar pinza",
        "At" => "En",
        "Cancel dart" => "Cancelar pinza",
        "Clear allowance" => "Quitar margen",
        "Cut-and-sewn dart…" => "Pinza cortada y cosida…",
        "Marks the sewing line; the cut edge is drawn unmarked." => {
            "Marca la línea de costura; el borde de corte se dibuja sin marcar."
        }
        "No notches on this boundary." => "No hay piquetes en este borde.",
        "Offset this boundary outward to make the cutting line" => {
            "Desplaza este borde hacia fuera para crear la línea de corte"
        }
        "Preview on the 2D board. Apply cuts away the triangle and sews its legs; the full contour is validated on Apply." => {
            "Vista previa en el tablero 2D. Aplicar recorta el triángulo y cose sus lados; el contorno completo se valida al Aplicar."
        }
        "Slit: 1 mm from each end; V: its full span stays inside" => {
            "Ranura: a 1 mm de cada extremo; V: todo su ancho queda dentro"
        }
        "Center from edge start" => "Centro desde el inicio del borde",
        "Intake width" => "Ancho de la pinza",
        "Inward depth" => "Profundidad hacia dentro",
        // Updates: Help › Check for updates…, its notice and Settings › Updates.
        "Check for updates…" => "Buscar actualizaciones…",
        "Updates" => "Actualizaciones",
        "Check automatically on startup" => "Comprobar automáticamente al iniciar",
        "Help › Check for updates… checks now. The check reads update.json from FashionCraft's releases; nothing about your projects is sent." => {
            "Ayuda › Buscar actualizaciones… comprueba ahora. La comprobación lee update.json de las versiones publicadas de FashionCraft; no se envía nada de tus proyectos."
        }
        "FashionCraft update" => "Actualización de FashionCraft",
        "Checking for updates…" => "Buscando actualizaciones…",
        "Downloading and verifying the update…" => "Descargando y verificando la actualización…",
        "FashionCraft {} is available" => "FashionCraft {} está disponible",
        "You have version {}." => "Tienes la versión {}.",
        "Release notes" => "Notas de la versión",
        "The ArtCraft launcher installs FashionCraft's updates: update it there." => {
            "El lanzador de ArtCraft instala las actualizaciones de FashionCraft: actualízalo allí."
        }
        "This copy is not updated in place: download the new version from the release page." => {
            "Esta copia no se actualiza en su sitio: descarga la versión nueva desde la página de la versión."
        }
        "Update and restart" => "Actualizar y reiniciar",
        "Open download page" => "Abrir la página de descarga",
        "Skip this version" => "Omitir esta versión",
        "Later" => "Más tarde",
        "Could not check for updates: {}" => "No se pudo buscar actualizaciones: {}",
        "Try again" => "Reintentar",
        "FashionCraft is up to date ({})." => "FashionCraft está al día ({}).",
        "Save or discard your changes first: updating restarts FashionCraft." => {
            "Guarda o descarta antes tus cambios: actualizar reinicia FashionCraft."
        }
        "update.json lists no file for this installation" => {
            "update.json no indica ningún archivo para esta instalación"
        }
        "The update stopped unexpectedly" => "La actualización se detuvo inesperadamente",
        // v0.2.7: corner treatments of the cutting contour.
        "Start corner" => "Esquina inicial",
        "End corner" => "Esquina final",
        "Corner treatment" => "Tratamiento de esquina",
        "Corner treatment needs a named outer or hole boundary" => {
            "El tratamiento de esquina necesita un borde exterior o de hueco con nombre"
        }
        "Miter" => "Inglete",
        "Mirrored hem" => "Dobladillo en espejo",
        "Mirrored hem (prev)" => "Dobladillo en espejo (anterior)",
        "Mirrored hem (next)" => "Dobladillo en espejo (siguiente)",
        "Squared 90°" => "Escuadra a 90°",
        "Squared 90° (prev)" => "Escuadra a 90° (anterior)",
        "Squared 90° (next)" => "Escuadra a 90° (siguiente)",
        "Angled cut" => "Corte en chaflán",
        "Prolonged" => "Prolongada",
        // v0.2.7: seam walking and matched notches.
        "Walk seam" => "Recorrer costura",
        "Walked" => "Recorrido",
        "Exit" => "Salir",
        "Add notch pair" => "Añadir par de piquetes",
        "Matched notches" => "Piquetes emparejados",
        "Matched notches added" => "Piquetes emparejados añadidos",
        "Ctrl+Z to undo" => "Ctrl+Z para deshacer",
        "Move along the seam or use Left/Right arrows · Shift+Click adds notches · Esc exits" => {
            "Desplázate por la costura o usa las flechas izquierda/derecha · Mayús+clic añade piquetes · Esc sale"
        }
        "Walk seam · click any sewn edge to roll side B along side A · Esc to exit" => {
            "Recorrer costura · haz clic en un borde cosido para rodar el lado B sobre el lado A · Esc para salir"
        }
        "Shift+Click · place matched notches on both sides in one undo step" => {
            "Mayús+clic · coloca piquetes emparejados en ambos lados en un solo paso de deshacer"
        }
        "Roll side B along stationary side A by arclength to check ease and notches" => {
            "Rueda el lado B sobre el lado A fijo, por longitud de arco, para comprobar el embebido y los piquetes"
        }
        "Roll side B along stationary side A on the 2D board to check ease and notches" => {
            "Rueda el lado B sobre el lado A fijo en el tablero 2D para comprobar el embebido y los piquetes"
        }
        "A matched notch pair is already at this seam position" => {
            "Ya hay un par de piquetes emparejados en esta posición de la costura"
        }
        "Side A needs a named polygon boundary for a notch" => {
            "El lado A necesita un borde de polígono con nombre para un piquete"
        }
        "Side B needs a named polygon boundary for a notch" => {
            "El lado B necesita un borde de polígono con nombre para un piquete"
        }
        "Notches require an editable polygon panel" => {
            "Los piquetes necesitan una pieza poligonal editable"
        }
        "Notch boundary must be an outer edge or hole rim" => {
            "El borde del piquete debe ser un borde exterior o el contorno de un hueco"
        }
        "A notch needs a named outer or hole boundary" => {
            "Un piquete necesita un borde exterior o de hueco con nombre"
        }
        // v0.2.7: glTF and FBX export options.
        "Export glTF" => "Exportar glTF",
        "Export FBX" => "Exportar FBX",
        "Rigged to the avatar skeleton" => "Con el esqueleto del avatar",
        "Needs an avatar in the scene" => "Necesita un avatar en la escena",
        "The avatar's skeleton is exported with the garment, and each garment vertex takes its skin weights from the nearest point of the body, bound in the pose of the export's first frame. Weld seams so both sides of a seam share the same weights." => {
            "El esqueleto del avatar se exporta con la prenda, y cada vértice de la prenda toma sus pesos de piel del punto más cercano del cuerpo, enlazados en la pose del primer fotograma exportado. Suelda las costuras para que ambos lados de una costura compartan los mismos pesos."
        }
        "A rigged export needs the avatar: add one to the scene, or turn off Rigged to the avatar skeleton" => {
            "Una exportación con esqueleto necesita el avatar: añade uno a la escena o desactiva Con el esqueleto del avatar"
        }
        // v0.2.7: fixed board silhouette & toolbar tooltips.
        "Front view of the avatar at the board origin, behind the pieces" => {
            "Vista frontal del avatar en el origen del tablero, detrás de las piezas"
        }
        "Create a rectangle, ellipse or polygon from exact millimetre dimensions" => {
            "Crea un rectángulo, elipse o polígono con medidas exactas en milímetros"
        }
        "Start or pause real-time cloth draping" => {
            "Inicia o pausa la caída de tela en tiempo real"
        }
        "Advance the cloth simulation by a single step" => {
            "Avanza la simulación de tela un solo paso"
        }
        "Move authored pins along with the posed or animated avatar" => {
            "Mueve los alfileres creados junto con el avatar posado o animado"
        }
        "Keep authored pins fixed in world space" => {
            "Mantiene los alfileres creados fijos en el espacio 3D"
        }
        "Let the selected seam break under high tension" => {
            "Permite que la costura seleccionada se rasgue bajo alta tensión"
        }
        "Configure breaking tension thresholds on seams" => {
            "Configura los umbrales de tensión de rotura en las costuras"
        }
        "Lay every piece flat in its 2D board position" => {
            "Coloca cada pieza plana en su posición del tablero 2D"
        }
        "Return selected pieces to their flat 3D arrangement" => {
            "Devuelve las piezas seleccionadas a su disposición 3D plana"
        }
        "Return every piece to its flat 3D arrangement" => {
            "Devuelve todas las piezas a su disposición 3D plana"
        }
        "Fold part of a piece across an internal line in 3D" => {
            "Dobla parte de una pieza sobre una línea interna en 3D"
        }
        "Transfer the previous avatar's drape onto the current body" => {
            "Transfiere la caída del avatar anterior al cuerpo actual"
        }
        "Rescale pattern pieces to fit the current avatar" => {
            "Reescala las piezas del patrón para ajustarlas al avatar actual"
        }
        "Sew partial spans chosen freely along two boundaries" => {
            "Cose tramos parciales elegidos libremente entre dos bordes"
        }
        "Sew several ordered segments to one or more opposite segments" => {
            "Cose varios segmentos en orden contra uno o más opuestos"
        }
        "Sew several partial spans in order across multiple edges" => {
            "Cose varios tramos parciales en orden a lo largo de varios bordes"
        }
        "Rebuild piece meshes with quad-dominant topology" => {
            "Reconstruye las mallas de las piezas con topología predominantemente de quads"
        }
        "Rebuild piece meshes with Delaunay triangles" => {
            "Reconstruye las mallas de las piezas con triángulos de Delaunay"
        }
        "Use a finer simulation mesh for crisp folds" => {
            "Usa una malla de simulación más fina para pliegues definidos"
        }
        "Use a coarser simulation mesh for faster draping" => {
            "Usa una malla de simulación más gruesa para simular más rápido"
        }
        "Place the sewn piece slightly outside its partner in 3D" => {
            "Coloca la pieza cosida ligeramente por fuera de su pareja en 3D"
        }
        "Place the sewn piece slightly inside its partner in 3D" => {
            "Coloca la pieza cosida ligeramente por dentro de su pareja en 3D"
        }
        "Place the sewn piece beside its partner in 3D" => {
            "Coloca la pieza cosida junto a su pareja en 3D"
        }
        "Hold selected pieces rigid as colliders during simulation" => {
            "Mantiene rígidas las piezas seleccionadas como colisionadores al simular"
        }
        "Let frozen pieces simulate normally again" => {
            "Permite que las piezas congeladas vuelvan a simular con normalidad"
        }
        "Temporarily stiffen selected pieces to help them settle" => {
            "Endurece temporalmente las piezas seleccionadas para ayudarlas a asentarse"
        }
        "Preserve the current draped shape of selected pieces" => {
            "Conserva la forma caída actual de las piezas seleccionadas"
        }
        "Exclude selected pieces from simulation" => {
            "Excluye de la simulación las piezas seleccionadas"
        }
        "Exclude selected pieces and their seams from simulation" => {
            "Excluye de la simulación las piezas seleccionadas y sus costuras"
        }
        "Include deactivated pieces back in simulation" => {
            "Vuelve a incluir las piezas desactivadas en la simulación"
        }
        "Rotate joints or apply poses to the avatar skeleton" => {
            "Rota articulaciones o aplica poses al esqueleto del avatar"
        }
        "Reshape the avatar from body measurements" => {
            "Remodela el avatar a partir de medidas corporales"
        }
        "Select every pattern piece on the board" => "Selecciona todas las piezas del tablero",
        "Copy selected pattern pieces to the clipboard" => {
            "Copia las piezas seleccionadas al portapapeles"
        }
        "Paste copied pattern pieces onto the board" => "Pega las piezas copiadas en el tablero",
        "Insert a contour point on the selected segment" => {
            "Inserta un punto de contorno en el segmento seleccionado"
        }
        "Round a corner or smooth the selected curve" => {
            "Redondea una esquina o suaviza la curva seleccionada"
        }
        "Extend the selected internal line to meet the piece outline" => {
            "Extiende la línea interna seleccionada hasta tocar el contorno"
        }
        "Trim or extend an internal line against the outline" => {
            "Recorta o extiende una línea interna contra el contorno"
        }
        "Replace part of the outer contour with an internal line" => {
            "Sustituye parte del contorno exterior por una línea interna"
        }
        "Drag on the 2D board to create an ellipse or circle piece" => {
            "Arrastra en el tablero 2D para crear una elipse o círculo"
        }
        "Drag on the 2D board to create a circular arc sector piece" => {
            "Arrastra en el tablero 2D para crear un sector de arco circular"
        }
        "Add a spiral flounce piece on the 2D board" => {
            "Añade un volante en espiral en el tablero 2D"
        }
        "Add a rectangular internal shape or cutout" => {
            "Añade una forma o recorte interno rectangular"
        }
        "Add an elliptical internal shape or cutout" => {
            "Añade una forma o recorte interno elíptico"
        }
        "Add an internal diamond dart inside the selected piece" => {
            "Añade una pinza romboidal interna dentro de la pieza seleccionada"
        }
        "Convert an internal shape into a separate pattern piece" => {
            "Convierte una forma interna en una pieza de patrón separada"
        }
        "Split a piece along the selected internal line and sew both halves" => {
            "Divide una pieza por la línea interna seleccionada y cose ambas mitades"
        }
        "Cut and open a piece along an internal line to add fullness" => {
            "Corta y abre una pieza sobre una línea interna para dar amplitud"
        }
        "Mirror and join a half-pattern across a straight fold edge" => {
            "Refleja y une medio patrón a través de un lomo recto"
        }
        "Join two sewn pieces into one along their shared seam" => {
            "Une dos piezas cosidas en una sola por su costura compartida"
        }
        "Create an independent copy of the selected piece" => {
            "Crea una copia independiente de la pieza seleccionada"
        }
        "Propose seams automatically from piece arrangement" => {
            "Propone costuras automáticamente según la colocación de las piezas"
        }
        "Compare boundary lengths across every seam" => {
            "Compara las longitudes de borde en cada costura"
        }
        "Paint shrinkage or stretch warmth onto pieces before draping" => {
            "Pinta encogimiento o elasticidad térmica sobre las piezas antes de simular"
        }
        "Reinforce a boundary or seam against stretching" => {
            "Refuerza un borde o costura contra el estiramiento"
        }
        "Apply stabilizing tape to the selected edge" => {
            "Aplica cinta estabilizadora al borde seleccionado"
        }
        "Place an image decal onto the selected pattern piece" => {
            "Coloca una imagen o estampado sobre la pieza seleccionada"
        }
        "Move, scale and rotate fabric texture UVs on pieces" => {
            "Mueve, escala y rota los UV de la textura textil en las piezas"
        }
        "Fold repeated pleats across the selected edge or internal lines" => {
            "Pliega tablas repetidas a lo largo del borde o líneas internas seleccionadas"
        }
        "Create a single knife or box pleat" => "Crea un pliegue o tabla individual",
        "Sew folded pleat intervals automatically" => {
            "Cose automáticamente los intervalos de pliegues doblados"
        }
        "Add decorative topstitching along a boundary" => {
            "Añade pespunte decorativo a lo largo de un borde"
        }
        "Add topstitching along a sewn seam" => "Añade pespunte a lo largo de una costura",
        "Add topstitching along a partial span of an edge" => {
            "Añade pespunte a lo largo de un tramo parcial de un borde"
        }
        "Add seam gathering ripples along a boundary or internal line" => {
            "Añade fruncido u ondulado a lo largo de un borde o línea interna"
        }
        "Add a corded piping trim along a boundary" => {
            "Añade un vivo acordonado a lo largo de un borde"
        }
        "Click on a piece in 2D to place buttons" => {
            "Haz clic en una pieza en 2D para colocar botones"
        }
        "Click on a piece in 2D to place buttonholes" => {
            "Haz clic en una pieza en 2D para colocar ojales"
        }
        "Connect buttons to matching buttonholes for simulation" => {
            "Conecta los botones con sus ojales correspondientes para la simulación"
        }
        "Attach a zipper trim along sewn boundaries" => {
            "Coloca una cremallera a lo largo de bordes cosidos"
        }
        "Select, points and Bézier handles · 2D rotation with the round handle" => {
            "Selección, puntos y manejadores Bézier · rotación 2D con el asa redonda"
        }
        "Move the selected panel's flat arrangement · G and R switch move and turn" => {
            "Mueve la disposición plana de la pieza seleccionada · G y R alternan mover y rotar"
        }
        "X/Y/Z rings · Shift for 15°" => "Anillos X/Y/Z · Mayús para 15°",
        "Drag the simulated cloth with the mouse" => "Arrastra la tela simulada con el ratón",
        "Pause and paint problem faces; export a diagnostic report" => {
            "Pausa y pinta las caras problemáticas; exporta un informe de diagnóstico"
        }
        "Click for a corner, click and drag for a curve" => {
            "Haz clic para esquina; haz clic y arrastra para curva"
        }
        "Drag between two corners to create fabric" => {
            "Arrastra entre dos esquinas para crear tela"
        }
        "Click a boundary to choose its panel, then draw inside; Enter to finish" => {
            "Haz clic en un borde para elegir su pieza y luego dibuja dentro; Enter termina"
        }
        "Drag a graphic to move it, its corners to scale, its top handle to turn" => {
            "Arrastra una gráfica para moverla, sus esquinas para escalar y su asa superior para girar"
        }
        "Click two points on the 2D board · Esc: clear" => {
            "Haz clic en dos puntos en el tablero 2D · Esc: limpiar"
        }
        "Choose two boundaries in the 2D or 3D views" => "Elige dos bordes en las vistas 2D o 3D",
        // Complete coverage for wrapped tr_ui/trf!, tr(), and exact status/UI strings.
        "{:.0} steps/s · {:.2}×" => "{} pasos/s · {}×",
        "Simulate the selected pieces {}× stiffer so they hold their shape while the garment settles; click again to return them to normal" => {
            "Simula las piezas seleccionadas {}× más rígidas para que mantengan su forma mientras se asienta la prenda; haz clic de nuevo para devolverlas a su rigidez normal"
        }
        "Capture could not be saved: {}" => "No se pudo guardar la captura: {}",
        "3D view saved as {} ({} × {} px)" => "Vista 3D guardada como {} ({} × {} px)",
        "Frames saved in {}; install ffmpeg to have them encoded as a video" => {
            "Fotogramas guardados en {}; instala ffmpeg para codificarlos como vídeo"
        }
        "{} of the focused point" => "{} del punto enfocado",
        "{} of the selected points" => "{} de los puntos seleccionados",
        "Line pieces up with {name}" => "Alinear piezas con {name}",
        "{} edge or centre of {name}" => "{} (borde o centro) de {name}",
        "Anchors not loaded: {e}" => "Anclajes no cargados: {e}",
        "The clipboard could not be read: {e}" => "No se pudo leer el portapapeles: {e}",
        "The picture on the clipboard could not be read: {e}" => {
            "No se pudo leer la imagen del portapapeles: {e}"
        }
        "A new conversation with {}." => "Una nueva conversación con {}.",
        "Could not save the key: {e}" => "No se pudo guardar la clave: {e}",
        "Could not remove the key: {e}" => "No se pudo quitar la clave: {e}",
        "Allowance must be in (0, {} mm]" => "El margen debe estar en (0, {} mm]",
        "Cutting line: {} points" => "Línea de corte: {} puntos",
        "Slit" => "Ranura",
        "Boundary has no measurable length" => "El borde no tiene longitud medible",
        "#{} at {:.1} mm · {:.1} mm · {}" => "#{} a {} mm · {} mm · {}",
        "slit" => "ranura",
        "→ Reference A" => "→ Referencia A",
        "→ Reference" => "→ Referencia",
        "→ Reference B" => "→ Referencia B",
        "○ Current" => "○ Actual",
        "● Proposed" => "● Propuesta",
        "Auto-scaled board view · Apply still validates the contour and seams." => {
            "Vista del tablero autoescalada · Aplicar sigue validando el contorno y las costuras."
        }
        "Choose a straight edge" => "Elige un borde recto",
        "Reference A · start → end" => "Referencia A · inicio → fin",
        "Reference B · start → end" => "Referencia B · inicio → fin",
        "Project onto the infinite line; endpoints do not clamp it." => {
            "Proyectar sobre la recta infinita; los extremos no la limitan."
        }
        "Signed distance from the reference start toward its end." => {
            "Distancia con signo desde el inicio de la referencia hacia su fin."
        }
        "Intersection of two infinite straight lines; not clamped to edge endpoints." => {
            "Intersección de dos rectas infinitas; no limitada a los extremos de los bordes."
        }
        "Offset from the projection; + follows a 90° turn in board coordinates." => {
            "Desplazamiento respecto a la proyección; + sigue un giro de 90° en coordenadas del tablero."
        }
        "Local result: X {:.2} mm · Y {:.2} mm" => "Resultado local: X {} mm · Y {} mm",
        "Boundary {name}" => "Borde {name}",
        "Measured {:.1} mm · deviation from target {:+.2} mm" => {
            "Medido {} mm · desviación respecto al objetivo {} mm"
        }
        "Rest area {:.3} m² · {} triangles" => "Área en reposo {} m² · {} triángulos",
        "Point {} · Construction" => "Punto {} · Construcción",
        "Could not start inspection: {}" => "No se pudo iniciar la inspección: {}",
        "Inspect collision mesh" => "Inspeccionar malla de colisión",
        "Check current initialization" => "Comprobar inicialización actual",
        "Static triangle surface used by collisions. Cosmetic visibility does not remove collision geometry." => {
            "Superficie estática de triángulos usada para colisiones. Ocultarla no quita su geometría de colisión."
        }
        "Pause simulation before checking initialization." => {
            "Pausa la simulación antes de comprobar la inicialización."
        }
        "VBD / OGC contact radius: {:.3} mm" => "Radio de contacto VBD / OGC: {} mm",
        "Reference penalty collider only: clearance {:.3} mm · stiffness {:.3e} N/m" => {
            "Solo colisionador de penalización de referencia: holgura {} mm · rigidez {} N/m"
        }
        "Inspecting a captured snapshot on CPU…" => {
            "Inspeccionando una instantánea capturada en CPU…"
        }
        "Current snapshot" => "Instantánea actual",
        "Stale snapshot — inspect again after editing or simulation" => {
            "Instantánea desactualizada: vuelve a inspeccionar tras editar o simular"
        }
        "Generation {} · captured at {:.6} s · CPU {:.2} ms" => {
            "Generación {} · capturada en {} s · CPU {} ms"
        }
        "{} vertices ({} referenced) · {} triangles" => {
            "{} vértices ({} referenciados) · {} triángulos"
        }
        "Size: {:.3} × {:.3} × {:.3} m" => "Tamaño: {} × {} × {} m",
        "Min: {:.3}, {:.3}, {:.3} m" => "Mín.: {}, {}, {} m",
        "Max: {:.3}, {:.3}, {:.3} m" => "Máx.: {}, {}, {} m",
        "Open edges: {} · nonmanifold edges: {}" => {
            "Bordes abiertos: {} · bordes no múltiples: {}"
        }
        "Inconsistent two-face edges: {} · duplicate faces: {}" => {
            "Bordes de dos caras incoherentes: {} · caras duplicadas: {}"
        }
        "Order-sensitive geometry fingerprint, not a security hash or collision certificate." => {
            "Huella geométrica sensible al orden, no un hash criptográfico ni certificado de colisión."
        }
        "Cloth initialization: not checked." => "Inicialización de la tela: sin comprobar.",
        "Captured state passed the existing VBD initialization checks." => {
            "El estado capturado superó las comprobaciones de inicialización VBD."
        }
        "The old captured state passed; the current state has not been checked." => {
            "La instantánea anterior pasó; el estado actual aún no se ha comprobado."
        }
        "Captured initialization failed: {}" => "Falló la inicialización capturada: {}",
        "No inspection yet. Analysis runs only when requested." => {
            "Aún sin inspección. El análisis solo se ejecuta cuando se solicita."
        }
        "Indexed topology only; no welding or avatar self-intersection test. Start checks use production sewing exclusions and do not certify global inside/outside containment. No repairs or solver changes." => {
            "Solo topología indexada; sin soldadura ni prueba de autointersección del avatar. Las comprobaciones iniciales usan exclusiones de costura y no certifican contención global interior/exterior. Sin reparaciones ni cambios en el solver."
        }
        "Free · snap off" => "Libre · imán desactivado",
        "Free" => "Libre",
        "Midpoint" => "Punto medio",
        "On edge · {:.1} mm" => "Sobre borde · {} mm",
        "Angle {:.1}°" => "Ángulo {}°",
        "Grid {:.1} mm" => "Rejilla {} mm",
        "Guide" => "Guía",
        "Aligned" => "Alineado",
        "Boundary: {}" => "Borde: {}",
        "{:.1} mm · same selection in 2D / 3D" => "{} mm · misma selección en 2D / 3D",
        "Snap to {} mm" => "Imán a {} mm",
        "Click a panel or boundary" => "Haz clic en una pieza o borde",
        "Internal line → {target} · Enter: finish · Esc: cancel" => {
            "Línea interna → {target} · Intro: terminar · Esc: cancelar"
        }
        "This panel has no editable points" => "Esta pieza no tiene puntos editables",
        "That point no longer exists" => "Ese punto ya no existe",
        "A contour needs at least three points" => "Un contorno necesita al menos tres puntos",
        "A seam uses this point's boundaries; delete the seam first" => {
            "Una costura usa los bordes de este punto; borra antes la costura"
        }
        "{edge} has a stored target; clear it first" => {
            "{edge} tiene un objetivo guardado; bórralo primero"
        }
        "{edge} is curved; make the corner sharp first" => {
            "{edge} es curvo; haz primero la esquina en ángulo"
        }
        "Perimeter {:.1} mm · {} corners" => "Perímetro {} mm · {} esquinas",
        "Insert point on {} · {:.1} mm" => "Insertar punto en {} · {} mm",
        "{name} · {:.1} mm true · {:.1} mm chord" => "{name} · {} mm real · {} mm cuerda",
        "{} guide · {}" => "Guía ({}) · {}",
        "Step {:.2} ms · detection {:.2} ms · seam gap {:.2} mm" => {
            "Paso {} ms · detección {} ms · hueco de costura {} mm"
        }
        "Extension: 95% of rest area ≤ {:.1}% · max {:.1}%" => {
            "Extensión: 95 % del área en reposo ≤ {} % · máx. {} %"
        }
        "High-pass RMS {:.3} mm · max {:.3} mm" => "RMS paso alto {} mm · máx. {} mm",
        "{} vertices with persistent oscillation" => "{} vértices con oscilación persistente",
        "Sample final state" => "Muestrear estado final",
        "Run a one-shot CPU audit after the next accepted step. If paused, this advances one step. It does not change contact coverage, the predictor or the rejection policy." => {
            "Ejecuta una auditoría única en CPU tras el siguiente paso aceptado. En pausa, avanza un paso. No cambia la cobertura de contacto, el predictor ni el criterio de rechazo."
        }
        "Sampling after the next accepted step…" => {
            "Muestreando tras el siguiente paso aceptado…"
        }
        "Final sample failed: {error}" => "Falló la muestra final: {error}",
        "Sampling is opt-in; no final-state sample has been accepted yet." => {
            "El muestreo es opcional; aún no se ha aceptado ninguna muestra de estado final."
        }
        "No final-state sample yet. Sampling is opt-in and runs after the next accepted step." => {
            "Aún no hay muestra de estado final. El muestreo es opcional y corre tras el siguiente paso aceptado."
        }
        "Import native garment template" => "Importar plantilla nativa de prenda",
        "Unsaved garment" => "Prenda sin guardar",
        "Save committed changes before continuing?" => {
            "¿Guardar los cambios confirmados antes de continuar?"
        }
        "Unfinished drawing/sewing drafts are not saved." => {
            "Los borradores sin terminar de dibujo o costura no se guardan."
        }
        "Yes: save · No: discard · Cancel: stay here." => {
            "Sí: guardar · No: descartar · Cancelar: quedarse aquí."
        }
        "Locate missing avatar OBJ" => "Localizar el OBJ del avatar que falta",
        "Open a recovery-*.json snapshot" => "Abrir una instantánea recovery-*.json",
        "Linked mirror {:?} · {partner}" => "Espejo enlazado {} · {partner}",
        "Select a panel before using Internal line" => {
            "Selecciona una pieza antes de usar Línea interna"
        }
        "The target panel no longer exists; select a piece and activate Internal line again" => {
            "La pieza de destino ya no existe; selecciona otra pieza y vuelve a activar Línea interna"
        }
        "Internal line · {name}" => "Línea interna · {name}",
        "{:.1} mm · sew in 2D / 3D · draggable points and tangents" => {
            "{} mm · cose en 2D / 3D · puntos y tangentes arrastrables"
        }
        "{} · step {:.1} ms · {} iterations" => "{} · paso {} ms · {} iteraciones",
        "Step {:.1} ms · {} iterations" => "Paso {} ms · {} iteraciones",
        " % of limit" => " % del límite",
        "{name} · stretch {elongation:+.1} % · {:.0} % of limit" => {
            "{name} · estiramiento {} % · {} % del límite"
        }
        "{name} · stretch {elongation:+.1} %" => "{name} · estiramiento {} %",
        "{name} · stretch {elongation:+.1} % · tension {:.0} N/m" => {
            "{name} · estiramiento {} % · tensión {} N/m"
        }
        "Save the garment" => "Guardar la prenda",
        "Add a garment" => "Añadir una prenda",
        "Save the avatar" => "Guardar el avatar",
        "Save the pose" => "Guardar la pose",
        "Open a pose" => "Abrir una pose",
        "{} faces marked" => "{} caras marcadas",
        "Put the {} layered pieces back on 0" => "Devolver las {} piezas con capa a 0",
        "Back to none" => "Volver a ninguna",
        "Double-click: {}" => "Doble clic: {}",
        "Click the first point · then click the second point" => {
            "Haz clic en el primer punto · luego haz clic en el segundo punto"
        }
        "Palette" => "Paleta",
        "Save the current colour in the project palette" => {
            "Guardar el color actual en la paleta del proyecto"
        }
        "Import DXF patterns" => "Importar patrones DXF",
        "Generic planar DXF · no AAMA/ASTM, automatic holes or sewing inference" => {
            "DXF plano genérico · sin AAMA/ASTM, huecos automáticos ni inferencia de costuras"
        }
        "mm per DXF unit (blank = file units)" => {
            "mm por unidad DXF (vacío = unidades del archivo)"
        }
        "Curve chord error (mm)" => "Error de cuerda en curvas (mm)",
        "Update preview" => "Actualizar vista previa",
        "Scale changed — update preview and review again" => {
            "Cambió la escala: actualiza la vista previa y revísala otra vez"
        }
        "{} paths · {} unsupported entities · {:.6} mm/unit{}" => {
            "{} trazos · {} entidades no compatibles · {} mm/unidad{}"
        }
        " (override)" => " (anulación)",
        " (file units)" => " (unidades del archivo)",
        "Preview shows up to 128 paths with display-only sampling. Select closed outlines below." => {
            "La vista previa muestra hasta 128 trazos con muestreo solo visual. Selecciona abajo los contornos cerrados."
        }
        "Layer: {}\nEntity: {}\n{}" => "Capa: {}\nEntidad: {}\n{}",
        "Closed panel outline" => "Contorno cerrado de pieza",
        "Unsupported entities ({})" => "Entidades no compatibles ({})",
        "Choose fabric" => "Elegir tela",
        "Grain: 90°. New pieces are arranged to the right of the avatar and cloth. Existing unchanged panels keep their drape; simulation caches rebuild." => {
            "Hilo: 90°. Las piezas nuevas se colocan a la derecha del avatar y la tela. Las piezas existentes sin cambios conservan su drapeado; las cachés de simulación se reconstruyen."
        }
        "Import only selected outlines; ignore all remaining paths and unsupported entities" => {
            "Importar solo los contornos seleccionados; ignorar el resto de trazos y entidades no compatibles"
        }
        "Add {} panel(s)" => "Añadir {} pieza(s)",
        "Individual authored pins" => "Alfileres individuales definidos",
        "Pins and freeze" => "Alfileres y congelado",
        "Selection: {points} contour points | Active panel: {pins} authored pins" => {
            "Selección: {points} puntos de contorno | Pieza activa: {pins} alfileres definidos"
        }
        "Pause simulation and finish placement before editing holds." => {
            "Pausa la simulación y termina la colocación antes de editar sujeciones."
        }
        "Unfreeze selected panels before editing their individual pins." => {
            "Descongela las piezas seleccionadas antes de editar sus alfileres individuales."
        }
        "Unfreeze all selected panels before releasing their pins together." => {
            "Descongela todas las piezas seleccionadas antes de soltar sus alfileres juntas."
        }
        "Unfreeze keeps individual pins. Legacy template pins are unchanged." => {
            "Descongelar conserva los alfileres individuales. Los alfileres heredados de la plantilla no cambian."
        }
        "Moving into the pose… {}" => "Pasando a la pose… {}",
        "Esc · cancel" => "Esc · cancelar",
        "Add avatar" => "Añadir avatar",
        "Preview A ↔ B" => "Vista previa A ↔ B",
        "boundary" => "borde",
        "From point {} to point {} · {:.1} mm" => "Del punto {} al punto {} · {} mm",
        "Group {name} · {members} lines" => "Grupo {name} · {members} líneas",
        "unresolved boundary" => "borde sin resolver",
        "Difference {:.1} mm" => "Diferencia {} mm",
        "Editing {id} · apply to commit" => "Editando {id} · pulsa Aplicar para confirmar",
        "edge" => "borde",
        "Outer edge {:.1} mm · {:.2} turns" => "Borde exterior {} mm · {} vueltas",
        "Hole {} · {} points" => "Agujero {} · {} puntos",
        "Presentation saved to {}" => "Presentación guardada en {}",
        "Presentation restored · camera, lighting, background and floor" => {
            "Presentación restaurada · cámara, iluminación, fondo y suelo"
        }
        "World-space lighting · presentation only" => {
            "Iluminación en espacio del mundo · solo presentación"
        }
        "Reset lighting" => "Restablecer iluminación",
        "Save replaces presentation.json in this session folder. Restore leaves the garment and simulation unchanged." => {
            "Guardar reemplaza presentation.json en esta carpeta de sesión. Restaurar deja la prenda y la simulación sin cambios."
        }
        "Import SVG patterns" => "Importar patrones SVG",
        "Choose SVG…" => "Elegir SVG…",
        "Physical units required · +Y down · no automatic holes or sewing" => {
            "Requiere unidades físicas · +Y hacia abajo · sin huecos ni costuras automáticas"
        }
        "Update preview and review the outlines again" => {
            "Actualiza la vista previa y revisa de nuevo los contornos"
        }
        "{} closed outlines · dimensions in millimetres" => {
            "{} contornos cerrados · medidas en milímetros"
        }
        "Display-only sampling; full geometry is used on Apply." => {
            "Muestreo solo visual; al Aplicar se usa la geometría completa."
        }
        "Conversion losses" => "Pérdidas de conversión",
        "New pieces are arranged to the right of the avatar and cloth. Existing panels keep their drape; caches rebuild. No seams are inferred." => {
            "Las piezas nuevas se colocan a la derecha del avatar y la tela. Las piezas existentes conservan su drapeado; las cachés se reconstruyen. No se infieren costuras."
        }
        "Accept these losses and import only the selected outlines" => {
            "Aceptar estas pérdidas e importar solo los contornos seleccionados"
        }
        "Open template as a new project?" => "¿Abrir plantilla como proyecto nuevo?",
        "Garment templates" => "Plantillas de prendas",
        "The current garment will be replaced. Your avatar and simulation settings will be kept." => {
            "La prenda actual se sustituirá. Tu avatar y ajustes de simulación se conservarán."
        }
        "The new project has no saved path. Its first save will ask for a filename." => {
            "El proyecto nuevo no tiene ruta guardada. Al guardarlo por primera vez se pedirá un nombre."
        }
        "Saving keeps committed geometry and placement. Unfinished drawing and sewing drafts are not saved." => {
            "Guardar conserva la geometría y colocación confirmadas. Los borradores sin terminar de dibujo y costura no se guardan."
        }
        "The current document has unsaved changes or unfinished edits." => {
            "El documento actual tiene cambios sin guardar o ediciones sin terminar."
        }
        "Save current, then open" => "Guardar el actual y abrir",
        "Discard changes and open" => "Descartar cambios y abrir",
        "Open template" => "Abrir plantilla",
        "Original examples · metres · uncalibrated fabrics · not production patterns" => {
            "Ejemplos originales · metros · telas sin calibrar · no son patrones de producción"
        }
        "{} panels · {} seams · units: metres" => "{} piezas · {} costuras · unidades: metros",
        "License: {}" => "Licencia: {}",
        "Choose an example or import a native template JSON file." => {
            "Elige un ejemplo o importa un archivo JSON de plantilla nativa."
        }
        "Import template JSON…" => "Importar JSON de plantilla…",
        "Use this template…" => "Usar esta plantilla…",
        "Open trim" => "Abrir avío",
        "View" => "Vista",
        "Look at the model from the {} direction" => "Ver el modelo desde la dirección {}",
        "Frame the garment and the mannequin" => "Encuadrar la prenda y el maniquí",
        "Frame the selected piece" => "Encuadrar la pieza seleccionada",
        "Swap back to the view from before the last preset or frame" => {
            "Volver a la vista anterior al último encuadre o vista predefinida"
        }
        "Switch between the matched perspective and orthographic projections" => {
            "Alternar entre las proyecciones perspectiva y ortográfica emparejadas"
        }
        "distance {:.2} m" => "distancia {} m",
        "Board view" => "Vista del tablero",
        "Rotate -90°" => "Rotar -90°",
        "Turn the board a quarter turn anticlockwise" => {
            "Girar el tablero un cuarto de vuelta en sentido antihorario"
        }
        "Rotate +90°" => "Rotar +90°",
        "Turn the board a quarter turn clockwise" => {
            "Girar el tablero un cuarto de vuelta en sentido horario"
        }
        "Board view angle in degrees" => "Ángulo de vista del tablero en grados",
        "Fit all" => "Encajar todo",
        "Fit every piece in the window" => "Encajar todas las piezas en la ventana",
        "Reset view" => "Restablecer vista",
        "Reset the rotation and fit the pieces again" => {
            "Restablecer la rotación y volver a encajar las piezas"
        }
        // Remaining tr() calls and exact UI/status strings.
        "Import a point cache" => "Importar una caché de puntos",
        "Folder for the OBJ sequence" => "Carpeta para la secuencia OBJ",
        "The video encoder stopped unexpectedly" => {
            "El codificador de vídeo se detuvo inesperadamente"
        }
        "Capture stopped: the 3D view is not on screen" => {
            "Captura detenida: la vista 3D no está en pantalla"
        }
        "Encoding the video…" => "Codificando el vídeo…",
        "the active piece" => "la pieza activa",
        "Horizontal" => "Horizontal",
        "Vertical" => "Vertical",
        "Choose B" => "Elegir B",
        "Subtract" => "Restar",
        "through" => "a través",
        "visible" => "visible",
        "lasso" => "lazo",
        "box" => "caja",
        " · too complex" => " · demasiado complejo",
        "Width of the image on the piece" => "Ancho de la imagen en la pieza",
        "Height of the image on the piece" => "Alto de la imagen en la pieza",
        "Centre across the piece" => "Centro a lo ancho de la pieza",
        "Centre along the piece" => "Centro a lo largo de la pieza",
        "add" => "añadir",
        "subtract" => "restar",
        "replace" => "reemplazar",
        "visible surface samples" => "muestras de superficie visible",
        "left hand" => "mano izquierda",
        "right hand" => "mano derecha",
        "left foot" => "pie izquierdo",
        "right foot" => "pie derecho",
        "Iso" => "Isométrica",
        "3/4 left" => "3/4 izquierda",
        "3/4 right" => "3/4 derecha",
        "Ambient" => "Ambiente",
        "Save presentation" => "Guardar presentación",
        "Restore presentation" => "Restaurar presentación",
        "Fast" => "Rápido",
        "Accurate" => "Preciso",
        "Quick previews; may need a final Accurate pass" => {
            "Vistas previas rápidas; puede requerir una pasada final en Preciso"
        }
        "The default balance of speed and accuracy" => {
            "El equilibrio predeterminado de velocidad y precisión"
        }
        "Smaller steps and more iterations: slower, for fitting" => {
            "Pasos más cortos y más iteraciones: más lento, para ajuste"
        }
        "Cotton" => "Algodón",
        "Grippy" => "Adherente",
        "Arc" => "Arco",
        "Measure" => "Medir",
        "Flip X" => "Voltear X",
        "Flip Y" => "Voltear Y",
        "Union" => "Unión",
        "Intersect" => "Intersección",
        "Teagan · T-shirt" => "Teagan · camiseta",
        "Titan · trouser block" => "Titan · patrón base de pantalón",
        "Jett · bomber" => "Jett · cazadora bomber",
        "Portrait 1080 × 1350" => "Retrato 1080 × 1350",
        "Vertical 1080 × 1920" => "Vertical 1080 × 1920",
        "Square 2048 × 2048" => "Cuadrado 2048 × 2048",
        "Cubic boundary example for editing and sewing experiments." => {
            "Ejemplo de borde cúbico para experimentos de edición y costura."
        }
        "Curved panels" => "Piezas curvas",
        "Local easing" => "Embebido local",
        "Nonuniform seam correspondence example with explicit easing." => {
            "Ejemplo de correspondencia de costura no uniforme con embebido explícito."
        }
        "Partial and chained seams" => "Costuras parciales y encadenadas",
        "Simple nonmatching seam example. Panels may be pinned; inspect before simulating." => {
            "Ejemplo sencillo de costura de distinta longitud. Las piezas pueden llevar alfileres; revisa antes de simular."
        }
        "Small fixture illustrating partial boundaries and ordered seam chains." => {
            "Ejemplo pequeño que ilustra bordes parciales y cadenas ordenadas de costuras."
        }
        "Two rectangles" => "Dos rectángulos",
        "Two-panel dress fixture for the 1.75 m MakeHuman mannequin. Check placement on other avatars." => {
            "Ejemplo de vestido de dos piezas para el maniquí MakeHuman de 1,75 m. Comprueba la colocación en otros avatares."
        }
        "Two-panel engineering fixture for the 1.75 m MakeHuman mannequin. Not a graded sewing pattern." => {
            "Ejemplo técnico de dos piezas para el maniquí MakeHuman de 1,75 m. No es un patrón graduado."
        }
        "Export DXF-AAMA / ASTM patterns" => "Exportar patrones DXF-AAMA / ASTM",
        "These edges have different lengths. Click Sew with easing to gather the longer side, or adjust the ranges." => {
            "Estos bordes tienen longitudes distintas. Pulsa Coser con embebido para fruncir el lado más largo, o ajusta los tramos."
        }
        "Move 3D" => "Mover en 3D",
        "Rotate 3D" => "Rotar en 3D",
        "Mark issue" => "Marcar problema",
        "Project" => "Proyectar",
        "Perpendicular" => "Perpendicular",
        "Intersection" => "Intersección",
        "Pin selected" => "Fijar lo seleccionado",
        "Unpin selected" => "Soltar lo seleccionado",
        "Release panel pins" => "Soltar alfileres de la pieza",
        "Freeze panel" => "Congelar pieza",
        "Unfreeze panel" => "Descongelar pieza",
        "Freeze selected panels" => "Congelar piezas seleccionadas",
        "Release selected panel pins" => "Soltar alfileres de piezas seleccionadas",
        "Unfreeze selected panels" => "Descongelar piezas seleccionadas",
        "End" => "Fin",
        "Click the segment to match lengths with · Esc cancels" => {
            "Haz clic en el segmento con el que igualar el largo · Esc cancela"
        }
        "Click a segment of the piece to bring here · Esc cancels" => {
            "Haz clic en un segmento de la pieza a traer aquí · Esc cancela"
        }
        "Click the internal line to group with · Esc cancels" => {
            "Haz clic en la línea interna con la que agrupar · Esc cancela"
        }
        "Mirror X" => "Espejo X",
        "Mirror Y" => "Espejo Y",
        "Inner length" => "Largo interior",
        "Inner width" => "Ancho interior",
        "Outer width" => "Ancho exterior",
        "Offset per turn" => "Desplazamiento por vuelta",
        "Stroke exceeds 4096 samples. Draw a shorter outline." => {
            "El trazo supera las 4096 muestras. Dibuja un contorno más corto."
        }
        "TOOLS" => "HERRAMIENTAS",
        "Choose a tool · click or press 1–8" => "Elige una herramienta · haz clic o pulsa 1–8",
        "Select pieces, points and handles" => "Selecciona piezas, puntos y asas",
        "Click corners · drag to draw curves" => "Haz clic en las esquinas · arrastra para curvas",
        "Drag opposite corners to create cloth" => {
            "Arrastra entre dos esquinas opuestas para crear tela"
        }
        "Connect named edges in 2D or 3D" => "Conecta bordes con nombre en 2D o 3D",
        "Arrange the active panel · G" => "Coloca la pieza activa · G",
        "Rotate the active panel · R" => "Rota la pieza activa · R",
        "Pull the simulated cloth" => "Tira de la tela simulada",
        "Click a panel boundary, then draw inside" => {
            "Haz clic en el borde de una pieza y luego dibuja dentro"
        }
        "Middle" => "Centro",
        "To X" => "A X",
        "To Y" => "A Y",
        "Center" => "Centrar",
        "To point X" => "Al punto X",
        "To point Y" => "Al punto Y",
        "Across" => "A lo ancho",
        "Down" => "Hacia abajo",
        "Fabric limit · tension ÷ limit tension" => "Límite textil · tensión ÷ tensión límite",
        "Strain |stretch − 1|" => "Deformación |estiramiento − 1|",
        "Building from a description" => "Creando desde una descripción",
        "Early alpha · built on ClothCraft by erythrofr and contributors" => {
            "Alfa temprana · basada en ClothCraft por erythrofr y colaboradores"
        }
        "over" => "encima",
        "under" => "debajo",
        "rectangle" => "rectángulo",
        "ellipse" => "elipse",
        "Topstitching" => "Pespunte",
        "Saves the JSON project, the patterns, the OBJ garment and the previews into the session folder." => {
            "Guarda el proyecto JSON, los patrones, la prenda OBJ y las vistas previas en la carpeta de sesión."
        }
        "Strengthened · simulated stiffer until released" => {
            "Reforzado · se simula más rígido hasta soltarlo"
        }
        "Back to the fabric's own stiffness" => "De vuelta a la rigidez propia de la tela",
        "Diamond dart (30 × 150 mm) added at the middle of the piece and sewn" => {
            "Pinza romboidal (30 × 150 mm) añadida en el centro de la pieza y cosida"
        }
        "Simulation paused · paint problem faces, then Export report" => {
            "Simulación en pausa · pinta las caras problemáticas y luego Exportar informe"
        }
        "Move mode · simulation paused · moved pieces keep their drape" => {
            "Modo mover · simulación en pausa · las piezas movidas conservan su drapeado"
        }
        "Edit mode · simulation paused" => "Modo edición · simulación en pausa",
        "Target length cleared" => "Longitud objetivo borrada",
        "Internal line: click inside a panel, or click its boundary to select it" => {
            "Línea interna: haz clic dentro de una pieza, o en su borde para seleccionarla"
        }
        "Finish or cancel the current internal line before choosing another panel" => {
            "Termina o cancela la línea interna actual antes de elegir otra pieza"
        }
        "All pieces unlocked in 2D" => "Todas las piezas desbloqueadas en 2D",
        "Internal lines locked in 2D: clicks and boxes now select only pieces" => {
            "Líneas internas bloqueadas en 2D: clics y cajas ahora solo seleccionan piezas"
        }
        "Internal lines unlocked in 2D" => "Líneas internas desbloqueadas en 2D",
        "Recovery opened · Save As to keep it" => {
            "Recuperación abierta · Guardar como para conservarla"
        }
        "Project opened" => "Proyecto abierto",
        "Internal line created · Sew to a boundary or add a ruffle in the inspector" => {
            "Línea interna creada · Cósela a un borde o añade un volante en el inspector"
        }
        "Ruffle created with ease · adjust its 3D placement before simulation" => {
            "Volante creado con embebido · ajusta su colocación 3D antes de simular"
        }
        "Eyedropper: click a piece in the 3D view" => {
            "Cuentagotas: haz clic en una pieza en la vista 3D"
        }
        "Isolating an empty selection: the 3D view stays empty until Shift+I" => {
            "Aislamiento de una selección vacía: la vista 3D queda vacía hasta Mayús+I"
        }
        "Library folder created" => "Carpeta de biblioteca creada",
        "Select cloth first: 3D Garment › Select mesh (brush, box or lasso)" => {
            "Selecciona tela primero: Prenda 3D › Seleccionar malla (pincel, caja o lazo)"
        }
        "Buttons fastened to their buttonholes" => "Botones abrochados en sus ojales",
        "Buttons unfastened" => "Botones desabrochados",
        "Frozen pieces are held already; unfreeze them to pin single points" => {
            "Las piezas congeladas ya están sujetas; descongélalas para fijar puntos sueltos"
        }
        "Those points are pinned already" => "Esos puntos ya están fijados",
        "No pins there" => "No hay alfileres ahí",
        "Click another internal line of this piece · Esc cancels" => {
            "Haz clic en otra línea interna de esta pieza · Esc cancela"
        }
        "Click a segment of a piece outline · Esc cancels" => {
            "Haz clic en un segmento del contorno de la pieza · Esc cancela"
        }
        "Lengths matched" => "Longitudes igualadas",
        "Piece matched up" => "Pieza emparejada",
        "Lines grouped · they move together" => "Líneas agrupadas · se mueven juntas",
        "First edge selected · click the second edge in either view" => {
            "Primer borde seleccionado · haz clic en el segundo borde en cualquiera de las vistas"
        }
        "Seam preview ready · click Sew beside the cursor or press Enter" => {
            "Vista previa de costura lista · haz clic en Coser junto al cursor o pulsa Intro"
        }
        "Export: {}" => "Exportación: {}",
        "Notch position must be inside the boundary" => {
            "La posición del piquete debe estar dentro del borde"
        }
        "Rotate mode · simulation paused · moved pieces keep their drape" => {
            "Modo rotar · simulación en pausa · las piezas movidas conservan su drapeado"
        }
        "Close shape" => "Cerrar forma",
        "Shared by {} pieces" => "Compartido por {} piezas",
        "This piece only" => "Solo esta pieza",
        "Selected pieces only" => "Solo las piezas seleccionadas",
        "Clone this fabric for the selected piece so other pieces keep their current look" => {
            "Clona este tejido para la pieza seleccionada para que las demás conserven su aspecto actual"
        }
        "Clone this fabric for the selected piece so other pieces keep their current look. Uncheck to update every piece sharing this fabric." => {
            "Clona este tejido para la pieza seleccionada para que las demás conserven su aspecto actual. Desmarca para actualizar todas las piezas que comparten este tejido."
        }
        "Decorative zipper" => "Cremallera decorativa",
        "Decorative zipper along one selected edge" => {
            "Cremallera decorativa en un borde seleccionado"
        }
        "Add a decorative zipper along one selected edge. For a working zipper, sew the two edges, select the seam, and enable Zipper in its properties." => {
            "Agrega una cremallera decorativa en un solo borde seleccionado. Para una cremallera funcional, cose ambos bordes, selecciona la costura y activa Cremallera en sus propiedades."
        }
        "Topstitching and decorative zippers go along one selected segment. For a working zipper, sew the two edges, select the seam, and enable Zipper in its properties." => {
            "Los pespuntes y las cremalleras decorativas se aplican en un solo segmento seleccionado. Para una cremallera funcional, cose ambos bordes, selecciona la costura y activa Cremallera en sus propiedades."
        }
        "Add a decorative 8 mm zipper 6 mm inside this single edge. For a working zipper, sew the two edges, select the seam, and enable Zipper in its properties." => {
            "Agrega una cremallera decorativa de 8 mm a 6 mm dentro de este único borde. Para una cremallera funcional, cose ambos bordes, selecciona la costura y activa Cremallera en sus propiedades."
        }
        "An outer contour edge cannot be deleted directly" => {
            "No se puede borrar directamente un borde del contorno exterior"
        }
        "Select one seam in the seam list to delete it" => {
            "Selecciona una costura en la lista de costuras para borrarla"
        }
        "+ Add layer" => "+ Añadir capa",
        "1 stored seam of archived pieces was removed" => {
            "se eliminó 1 costura guardada de piezas archivadas"
        }
        "Switch to Edit to delete the selected point" => {
            "Cambia a Editar para borrar el punto seleccionado"
        }
        "Select one editable point to delete it" => "Selecciona un punto editable para borrarlo",
        "Nothing to delete" => "Nada que borrar",
        "Texture (this piece only)" => "Textura (solo esta pieza)",
        "Repeat and turn apply only to the selected piece" => {
            "La repetición y el giro se aplican solo a la pieza seleccionada"
        }
        "Rename…" => "Renombrar…",
        "Rename piece" => "Renombrar pieza",
        "Internal shape created · Cut as a hole or sew in the inspector" => {
            "Forma interna creada · Recórtala como hueco o cósela en el inspector"
        }
        "An internal shape needs at least 3 points" => {
            "Una forma interna necesita al menos 3 puntos"
        }
        "Internal shape tangents must match its points" => {
            "Las tangentes de la forma interna deben coincidir con sus puntos"
        }
        "Internal shapes require a drafted panel" => {
            "Las formas internas requieren una pieza trazada"
        }
        "Select at least one panel" => "Selecciona al menos una pieza",
        "Panel not found" => "Pieza no encontrada",
        "Fabric not found" => "Tejido no encontrado",
        "Piece name cannot be empty" => "El nombre de la pieza no puede estar vacío",
        "Piece name must be 80 characters or fewer" => {
            "El nombre de la pieza debe tener 80 caracteres o menos"
        }
        "Piece name contains control characters" => {
            "El nombre de la pieza contiene caracteres de control"
        }
        "Piece already has this name" => "La pieza ya tiene este nombre",
        "Uncalibrated woven reference" => "Tejido de referencia sin calibrar",
        "Copy of {}" => "Copia de {}",
        "front" => "delantero",
        "back" => "espalda",
        "front left" => "delantero izquierdo",
        "front right" => "delantero derecho",
        "back left" => "espalda izquierda",
        "back right" => "espalda derecha",
        "bodice front left" => "cuerpo delantero izquierdo",
        "bodice front right" => "cuerpo delantero derecho",
        "bodice front" => "cuerpo delantero",
        "bodice back" => "cuerpo espalda",
        "bodice" => "cuerpo",
        "side front left" => "costadillo delantero izquierdo",
        "side front right" => "costadillo delantero derecho",
        "side back left" => "costadillo espalda izquierdo",
        "side back right" => "costadillo espalda derecho",
        "lapel" => "solapa",
        "lapel left" => "solapa izquierda",
        "lapel right" => "solapa derecha",
        "collar" => "cuello",
        "upper collar" => "cuello superior",
        "under collar" => "bajo cuello",
        "collar stand" => "pie de cuello",
        "collar fall" => "caída de cuello",
        "sleeve" => "manga",
        "sleeve left" => "manga izquierda",
        "sleeve right" => "manga derecha",
        "sleeve upper left" => "hoja superior de manga izquierda",
        "sleeve upper right" => "hoja superior de manga derecha",
        "sleeve under left" => "hoja inferior de manga izquierda",
        "sleeve under right" => "hoja inferior de manga derecha",
        "cuff" => "puño",
        "cuff left" => "puño izquierdo",
        "cuff right" => "puño derecho",
        "belt" => "cinturón",
        "belt left" => "cinturón izquierdo",
        "belt right" => "cinturón derecho",
        "welt" => "vivo",
        "welt left" => "vivo izquierdo",
        "welt right" => "vivo derecho",
        "pocket" => "bolsillo",
        "pocket left" => "bolsillo izquierdo",
        "pocket right" => "bolsillo derecho",
        "pocket flap" => "tapa de bolsillo",
        "pocket bag" => "fondo de bolsillo",
        "hood" => "capucha",
        "hood left" => "capucha izquierda",
        "hood right" => "capucha derecha",
        "waistband" => "cinturilla",
        "yoke" => "canesú",
        "placket" => "tapeta",
        "facing" => "vista",
        "lining" => "forro",
        "skirt front" => "falda delantera",
        "skirt back" => "falda espalda",
        "trouser front" => "pantalón delantero",
        "trouser back" => "pantalón trasero",
        "panel" => "pieza",
        "screenshot" => "captura de pantalla",
        "scene_summary" => "resumen de escena",
        "piece_detail" => "detalle de pieza",
        "select" => "seleccionar",
        "command_list" => "lista de comandos",
        "command_run" => "ejecutar comando",
        "draft_garment" => "trazar prenda",
        "garment_spec" => "especificación de prenda",
        "create_piece" => "crear pieza",
        "move_points" => "mover puntos",
        "set_segment_length" => "definir longitud de segmento",
        "add_point" => "añadir punto",
        "add_dart" => "añadir pinza",
        "add_pleats" => "añadir pliegues",
        "piece_edit" => "editar pieza",
        "sew" => "coser",
        "seam_edit" => "editar costura",
        "place_piece" => "colocar pieza",
        "open_attachment" => "abrir adjunto",
        "set_fabric" => "cambiar tejido",
        "set_fabric_parameters" => "ajustar parámetros del tejido",
        "set_color" => "cambiar color",
        "set_avatar" => "cambiar avatar",
        "set_pose" => "cambiar pose",
        "grading" => "escalado",
        "size_chart" => "tabla de tallas",
        "simulate" => "simular",
        "render" => "renderizar",
        "save_project" => "guardar proyecto",
        "export_garment" => "exportar prenda",
        "OGC separation is numerically unresolved; state unchanged. Inspect or rearrange the touching region" => {
            "La separación OGC no se ha podido resolver numéricamente; el estado no ha cambiado. Inspecciona o recoloca la zona en contacto"
        }
        "OGC initial touching/coplanar features: separation must be positive" => {
            "Elementos OGC inicialmente en contacto o coplanares: la separación debe ser positiva"
        }
        "GPU OGC trust-region check failed; state unchanged" => {
            "Falló la comprobación OGC de región de confianza en GPU; el estado no ha cambiado"
        }
        "f64 OGC trust-region check failed; state unchanged" => {
            "Falló la comprobación OGC de región de confianza en f64; el estado no ha cambiado"
        }
        "Seam block OGC trust-region check failed; state unchanged" => {
            "Falló la comprobación OGC del bloque de costura; el estado no ha cambiado"
        }
        "OGC zero separation; step rejected, reset the arrangement" => {
            "Separación OGC nula; paso rechazado, restablece la colocación"
        }
        "OGC trust-region invariant failed" => "Falló el invariante de región de confianza OGC",
        "OGC degenerate face; step rejected" => "Cara degenerada OGC; paso rechazado",
        "OGC degenerate initial face" => "Cara inicial degenerada OGC",
        "Non-finite VBD local energy, gradient, or Hessian; state unchanged" => {
            "Energía local, gradiente o matriz hessiana VBD no finitos; el estado no ha cambiado"
        }
        "shoulder-right" => "hombro derecho",
        "shoulder-left" => "hombro izquierdo",
        "side-right" => "costado derecho",
        "side-left" => "costado izquierdo",
        "sleeve-right" => "manga derecha",
        "sleeve-left" => "manga izquierda",
        "sleeve-right-front" => "manga derecha delantera",
        "sleeve-left-front" => "manga izquierda delantera",
        "sleeve-right-back" => "manga derecha espalda",
        "sleeve-left-back" => "manga izquierda espalda",
        "sleeve-right-underarm" => "bajo manga derecha",
        "sleeve-left-underarm" => "bajo manga izquierda",
        "cuff-right" => "puño derecho",
        "cuff-left" => "puño izquierdo",
        "cuff-right-attach" => "unión del puño derecho",
        "cuff-left-attach" => "unión del puño izquierdo",
        "cuff-right-closing" => "cierre del puño derecho",
        "cuff-left-closing" => "cierre del puño izquierdo",
        "collar-attach" => "unión del cuello",
        "collar-stand-attach" => "unión del pie de cuello",
        "collar-upper-attach" => "unión de la pala del cuello",
        "collar-roll" => "quiebre del cuello",
        "collar-closing" => "cierre del cuello",
        "lapel-right-roll" => "quiebre de solapa derecha",
        "lapel-left-roll" => "quiebre de solapa izquierda",
        "belt-closing" => "cierre del cinturón",
        "belt-side-right" => "cinturón costado derecho",
        "belt-side-left" => "cinturón costado izquierdo",
        "welt-right" => "vivo derecho",
        "welt-left" => "vivo izquierdo",
        "welt-right-stitch" => "pespunte del vivo derecho",
        "welt-left-stitch" => "pespunte del vivo izquierdo",
        "pocket-right-stitch" => "pespunte del bolsillo derecho",
        "pocket-left-stitch" => "pespunte del bolsillo izquierdo",
        "pocket-stitch" => "pespunte del bolsillo",
        "pocket-attach" => "unión del bolsillo",
        "hood-attach" => "unión de la capucha",
        "hood-crown" => "corona de la capucha",
        "hood-right" => "capucha derecha",
        "hood-left" => "capucha izquierda",
        "hood-seam" => "costura de la capucha",
        "placket-base" => "base de la tapeta",
        "placket-over-attach" => "unión de tapeta superior",
        "placket-under-attach" => "unión de tapeta inferior",
        "front-center" => "centro delantero",
        "back-center" => "centro espalda",
        "centre-seam" => "costura central",
        "hem-band" => "cinturilla del bajo",
        "hem-band-attach" => "unión del bajo",
        "hem-band-closing" => "cierre de cinturilla del bajo",
        "raglan-front-right" => "raglán delantero derecho",
        "raglan-front-left" => "raglán delantero izquierdo",
        "raglan-back-right" => "raglán espalda derecho",
        "raglan-back-left" => "raglán espalda izquierdo",
        "waist" => "cintura",
        "waist-front" => "cintura delantera",
        "waist-back" => "cintura espalda",
        "waist-right" => "cintura derecha",
        "waist-left" => "cintura izquierda",
        "waistband-attach" => "unión de la pretina",
        "waistband-closing" => "cierre de la pretina",
        "waistband-front" => "pretina delantera",
        "waistband-back" => "pretina espalda",
        "waistband-right" => "pretina derecha",
        "waistband-left" => "pretina izquierda",
        "crotch" => "tiro",
        "inseam-right" => "entrepierna derecha",
        "inseam-left" => "entrepierna izquierda",
        "outseam-right" => "costado exterior derecho",
        "outseam-left" => "costado exterior izquierdo",
        "bust-dart-right" => "pinza de pecho derecha",
        "bust-dart-left" => "pinza de pecho izquierda",
        "auto-seam" => "autocostura",
        "boundary:top" => "borde superior",
        "boundary:bottom" => "borde inferior",
        "boundary:left" => "borde izquierdo",
        "boundary:right" => "borde derecho",
        "boundary:hem" => "bajo",
        "boundary:hem-right" => "bajo derecho",
        "boundary:hem-left" => "bajo izquierdo",
        "boundary:armhole" => "sisa",
        "boundary:armhole-right" => "sisa derecha",
        "boundary:armhole-left" => "sisa izquierda",
        "boundary:neck" => "escote",
        "boundary:neck-front" => "escote delantero",
        "boundary:neck-back" => "escote espalda",
        "boundary:neck-right" => "escote derecho",
        "boundary:neck-left" => "escote izquierdo",
        "boundary:neck-mid-right" => "escote medio derecho",
        "boundary:neck-mid-left" => "escote medio izquierdo",
        "boundary:neck-end-right" => "extremo derecho de escote",
        "boundary:neck-end-left" => "extremo izquierdo de escote",
        "boundary:neck-bottom" => "base de escote",
        "boundary:neck-seam" => "costura de cuello",
        "boundary:neckline" => "línea de escote",
        "boundary:cap" => "copa",
        "boundary:underarm" => "bajo manga",
        "boundary:underarm-front" => "bajo manga delantero",
        "boundary:underarm-back" => "bajo manga espalda",
        "boundary:cuff" => "puño",
        "boundary:shoulder" => "hombro",
        "boundary:side" => "costado",
        "boundary:inseam" => "entrepierna",
        "boundary:outseam" => "costado exterior",
        "boundary:outseam-upper" => "costado exterior superior",
        "boundary:outseam-lower" => "costado exterior inferior",
        "boundary:front" => "delantero",
        "boundary:back" => "espalda",
        "boundary:front-right" => "delantero derecho",
        "boundary:front-left" => "delantero izquierdo",
        "boundary:back-right" => "espalda derecha",
        "boundary:back-left" => "espalda izquierda",
        "boundary:front-edge" => "canto delantero",
        "boundary:front-edge-right" => "canto delantero derecho",
        "boundary:front-edge-left" => "canto delantero izquierdo",
        "boundary:back-edge" => "canto de espalda",
        "boundary:gorge-right" => "escote derecho de solapa",
        "boundary:gorge-left" => "escote izquierdo de solapa",
        "boundary:lapel-gorge-right" => "escote de solapa derecho",
        "boundary:lapel-gorge-left" => "escote de solapa izquierdo",
        "boundary:lapel-edge-right" => "canto de solapa derecho",
        "boundary:lapel-edge-left" => "canto de solapa izquierdo",
        "boundary:lapel-notch-right" => "muesca de solapa derecha",
        "boundary:lapel-notch-left" => "muesca de solapa izquierda",
        "boundary:lapel-top-right" => "borde superior de solapa derecha",
        "boundary:lapel-top-left" => "borde superior de solapa izquierda",
        "boundary:roll" => "quiebre",
        "boundary:roll-line" => "línea de quiebre",
        "boundary:roll-right" => "quiebre derecho",
        "boundary:roll-left" => "quiebre izquierdo",
        "boundary:attach" => "unión",
        "boundary:attach-right" => "unión derecha",
        "boundary:attach-left" => "unión izquierda",
        "boundary:attach-back" => "unión espalda",
        "boundary:free" => "borde libre",
        "boundary:free-right" => "borde libre derecho",
        "boundary:free-left" => "borde libre izquierdo",
        "boundary:free-back-right" => "borde libre espalda derecho",
        "boundary:free-back-left" => "borde libre espalda izquierdo",
        "boundary:base" => "base",
        "boundary:base-right" => "base derecha",
        "boundary:base-left" => "base izquierda",
        "boundary:centre" => "centro",
        "boundary:centre-front" => "centro delantero",
        "boundary:centre-back" => "centro espalda",
        "boundary:outer" => "borde exterior",
        "boundary:inner" => "borde interior",
        "boundary:crown" => "corona",
        "boundary:leg" => "pernera",
        "boundary:leg-right" => "pernera derecha",
        "boundary:leg-left" => "pernera izquierda",
        "boundary:hip" => "cadera",
        "boundary:hip-right" => "cadera derecha",
        "boundary:hip-left" => "cadera izquierda",
        "boundary:waist-front-right" => "cintura delantera derecha",
        "boundary:waist-front-left" => "cintura delantera izquierda",
        "boundary:waist-back-right" => "cintura espalda derecha",
        "boundary:waist-back-left" => "cintura espalda izquierda",
        "boundary:raglan-front" => "raglán delantero",
        "boundary:raglan-back" => "raglán espalda",
        "boundary:raglan-right" => "raglán derecho",
        "boundary:raglan-left" => "raglán izquierdo",
        "boundary:slit-right" => "abertura derecha",
        "boundary:slit-left" => "abertura izquierda",
        "boundary:slit-base" => "base de abertura",
        "boundary:strap-right" => "tirante derecho",
        "boundary:strap-left" => "tirante izquierdo",
        "boundary:strap-inner" => "interior del tirante",
        "boundary:strap-outer" => "exterior del tirante",
        "boundary:strap-root" => "raíz del tirante",
        "boundary:strap-root-right" => "raíz del tirante derecho",
        "boundary:strap-root-left" => "raíz del tirante izquierdo",
        "boundary:gusset" => "fuelle",
        "boundary:gusset-front" => "fuelle delantero",
        "boundary:gusset-side" => "lateral del fuelle",
        "boundary:pouch" => "bolsa frontal",
        "boundary:pouch-right" => "bolsa frontal derecha",
        "boundary:pouch-left" => "bolsa frontal izquierda",
        "boundary:cup-right" => "copa derecha",
        "boundary:cup-left" => "copa izquierda",
        "boundary:placket-over" => "tapeta superior",
        "boundary:placket-under" => "tapeta inferior",
        "boundary:end-a" => "extremo A",
        "boundary:end-b" => "extremo B",
        "boundary:end-front" => "extremo delantero",
        "boundary:end-back" => "extremo espalda",
        "boundary:end-centre" => "extremo central",
        "boundary:end-side" => "extremo lateral",
        "boundary:end-plus" => "extremo +",
        "boundary:end-minus" => "extremo −",
        "boundary:plus" => "lado +",
        "boundary:minus" => "lado −",
        "boundary:top-right" => "superior derecho",
        "boundary:top-left" => "superior izquierdo",
        "boundary:bottom-right" => "inferior derecho",
        "boundary:bottom-left" => "inferior izquierdo",
        "boundary:top-side-right" => "costado superior derecho",
        "boundary:top-side-left" => "costado superior izquierdo",
        "boundary:style" => "corte de estilo",
        "boundary:fold" => "doblez",
        "boundary:cut" => "corte",
        "boundary:dart" => "pinza",
        "boundary:pocket" => "bolsillo",
        "boundary:button-bar" => "presilla de botón",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn copies_are_named_in_the_interface_language() {
        use super::{Language, copy_name};
        assert_eq!(
            copy_name(Language::Spanish, "Manga mirror").as_deref(),
            Some("Manga (espejo)")
        );
        assert_eq!(
            copy_name(Language::Spanish, "Delantero copy").as_deref(),
            Some("Delantero (copia)")
        );
        assert_eq!(copy_name(Language::English, "Manga mirror"), None);
        assert_eq!(copy_name(Language::Spanish, "Espejo"), None);
        assert_eq!(
            copy_name(Language::Chinese, "Manga mirror").as_deref(),
            Some("Manga 镜像")
        );
        assert_eq!(
            copy_name(Language::Chinese, "Delantero copy").as_deref(),
            Some("Delantero 副本")
        );
        assert_eq!(
            copy_name(Language::Portuguese, "Manga mirror").as_deref(),
            Some("Manga (espelho)")
        );
        assert_eq!(
            copy_name(Language::Portuguese, "Frente copy").as_deref(),
            Some("Frente (cópia)")
        );
    }

    #[test]
    fn status_messages_with_values_are_translated_around_them() {
        use super::{Language, status};
        assert_eq!(
            status(Language::Spanish, "Capturing the take… frame 3 of 40"),
            "Capturando la toma… fotograma 3 de 40"
        );
        assert_eq!(
            status(
                Language::Spanish,
                "144 pins added · the points stay where they are"
            ),
            "144 alfileres añadidos · los puntos se quedan donde están"
        );
        assert_eq!(
            status(
                Language::Spanish,
                "Exported a.glb: 10 vertices, 4 faces, 0 textures"
            ),
            "Exportado a.glb: 10 vértices, 4 caras, 0 texturas"
        );
        // Exact messages first; unknown ones and English stay as they are.
        assert_eq!(status(Language::Spanish, "Pressure"), "Presión");
        assert_eq!(
            status(
                Language::Spanish,
                "Graphic logo lies outside the new outline; move it first"
            ),
            "El gráfico logo queda fuera del contorno nuevo; muévelo antes"
        );
        assert_eq!(status(Language::Spanish, "Something new"), "Something new");
        // In Chinese, a value is translated too when it is a word of the table.
        assert_eq!(
            status(Language::Chinese, "Capturing the take… frame 3 of 40"),
            "正在捕获录制… 第 3 帧，共 40 帧"
        );
        assert_eq!(
            status(
                Language::Chinese,
                "144 pins added · the points stay where they are"
            ),
            "已添加 144 个固定针 · 各点保持原位"
        );
        assert_eq!(
            status(
                Language::Chinese,
                "3 pieces back on the arrangement · the rest keeps its drape"
            ),
            "3 个裁片已回到排布位置 · 其余裁片保持原有垂坠"
        );
        assert_eq!(
            status(
                Language::Chinese,
                "3 panels selected · subtract · through · moved pieces keep their drape"
            ),
            "已选中 3 个裁片 · 减选 · 穿透选择 · 移动的裁片保持原有垂坠"
        );
        assert_eq!(status(Language::Chinese, "Pressure"), "压力");
        // The most particular template wins: a message with the take is not "Exported {}" alone.
        assert_eq!(status(Language::Chinese, "Exported a.glb"), "已导出 a.glb");
        assert_eq!(
            status(
                Language::Chinese,
                "Exported a.glb with the take as an animation"
            ),
            "已导出 a.glb（含录制的动画）"
        );
        assert_eq!(status(Language::Chinese, "Something new"), "Something new");
        assert_eq!(
            status(Language::Portuguese, "Capturing the take… frame 3 of 40"),
            "Capturando a tomada… quadro 3 de 40"
        );
        assert_eq!(
            status(
                Language::Portuguese,
                "144 pins added · the points stay where they are"
            ),
            "144 alfinetes adicionado(s) · os pontos permanecem onde estão"
        );
        assert_eq!(
            status(Language::English, "Capturing the take… frame 3 of 40"),
            "Capturing the take… frame 3 of 40"
        );
        // Every template has a translation with as many values.
        for (template, translation) in super::STATUS_TEMPLATES {
            assert_eq!(
                template.matches("{}").count(),
                translation.matches("{}").count(),
                "{template}"
            );
            assert!(!template.contains("{}{}"), "{template}");
        }
        // A Chinese template keeps every value of its English one.
        for (template, translation) in super::chinese::STATUS_TEMPLATES {
            assert_eq!(
                template.matches("{}").count(),
                translation.matches("{}").count(),
                "{template}"
            );
        }
    }

    #[test]
    fn status_templates_have_portuguese_names() {
        let untranslated: Vec<&str> = STATUS_TEMPLATES
            .iter()
            .map(|(template, _)| *template)
            .filter(|template| {
                !portuguese::STATUS_TEMPLATES
                    .iter()
                    .any(|(en, pt)| en == template && pt != template)
            })
            .collect();
        assert!(
            untranslated.is_empty(),
            "no Portuguese for {untranslated:?}"
        );
        for (template, translation) in portuguese::STATUS_TEMPLATES {
            assert_eq!(
                template.matches("{}").count(),
                translation.matches("{}").count(),
                "{template}"
            );
        }
    }

    use super::super::menus::{Item, MENUS};
    use super::*;

    fn labels(items: &[Item], out: &mut Vec<&'static str>) {
        for item in items {
            match *item {
                Item::Run(label, _) => out.push(label),
                Item::Sub(label, inner) => {
                    out.push(label);
                    labels(inner, out);
                }
                _ => {}
            }
        }
    }

    #[test]
    fn every_menu_label_has_a_spanish_name() {
        let mut all = vec![];
        for (title, items) in MENUS {
            all.push(*title);
            labels(items, &mut all);
        }
        let missing: Vec<_> = all.iter().filter(|l| spanish(l).is_none()).collect();
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
        assert_eq!(tr(Language::Spanish, "Freeze"), "Congelar");
        assert_eq!(tr(Language::English, "Freeze"), "Freeze");
        assert_eq!(tr(Language::Spanish, "Something new"), "Something new");
    }

    #[test]
    fn every_menu_label_has_a_portuguese_name() {
        let mut all = vec![];
        for (title, items) in MENUS {
            all.push(*title);
            labels(items, &mut all);
        }
        let missing: Vec<_> = all
            .iter()
            .filter(|l| portuguese::portuguese(l).is_none())
            .collect();
        assert!(missing.is_empty(), "no Portuguese for {missing:?}");
        assert_eq!(tr(Language::Portuguese, "Freeze"), "Congelar");
        assert_eq!(tr(Language::Portuguese, "Something new"), "Something new");
    }

    #[test]
    fn every_pose_preset_has_a_spanish_name() {
        for name in fashioncraft::avatar_rig::PRESETS {
            assert!(spanish(name).is_some(), "no Spanish for the pose {name}");
        }
        assert_eq!(tr(Language::Spanish, "Relaxed"), "Relajada");
        assert_eq!(tr(Language::Spanish, "Arms down"), "Brazos abajo");
    }

    #[test]
    fn every_pose_preset_has_a_portuguese_name() {
        for name in fashioncraft::avatar_rig::PRESETS {
            assert!(
                portuguese::portuguese(name).is_some(),
                "no Portuguese for the pose {name}"
            );
        }
        assert_eq!(tr(Language::Portuguese, "Relaxed"), "Relaxado");
        assert_eq!(tr(Language::Portuguese, "Arms down"), "Braços abaixados");
    }

    #[test]
    fn brazilian_sewing_terms_are_distinct() {
        let t = |text| tr(Language::Portuguese, text);
        assert_eq!(t("Dart"), "Pence");
        assert_eq!(t("Pleats"), "Pregas");
        assert_eq!(t("grain"), "fio");
        assert_eq!(t("Weft"), "Trama");
        assert_eq!(t("Bias"), "Viés");
        assert_eq!(t("Cantilever"), "Balanço");
        assert_eq!(t("Warp overhang"), "Saliência da urdidura");
        assert_eq!(t("yoke"), "pala");
        assert_eq!(t("boundary:armhole"), "borda:cava");
        assert_eq!(t("waistband"), "cós");
        assert_eq!(t("Piping"), "Vivo");
        assert_eq!(t("facing"), "vista");
        assert_eq!(t("Notch"), "Piquete");
        assert_eq!(t("Tack"), "Alinhavo");
    }

    /// Every label of the Preferences window, the viewport display menu, the dock, the
    /// simulation states and the welcome card has its Spanish.
    #[test]
    fn no_untranslated_strings_in_settings_and_chrome() {
        let labels = [
            // Preferences.
            "Preferences",
            "Appearance",
            "Theme",
            "Light",
            "Dark",
            "Language",
            "Keyboard map",
            "Compatible",
            "FashionCraft classic",
            "Navigation",
            "Board",
            "Snap step (mm)",
            "Overlays",
            "Seam links enabled at startup",
            "Wireframe enabled at startup",
            "Dock",
            "Fold the dock to its icon rail when the 2D view gets narrow",
            "Floating panel opacity",
            "Simulation defaults for next launch",
            "Time step (s)",
            "Iterations",
            "AI agents",
            "Restore defaults",
            "Stored in the session folder as",
            "Language of the menus and the tool rows of the views",
            "Viewport appearance: use the gear above the 3D view. Pane sizes: drag a divider; double-click to reset.",
            // Viewport display.
            "VIEWPORT DISPLAY",
            "Anti-aliasing",
            "Off",
            "Background",
            "Neutral",
            "Studio",
            "Gradient",
            "Top color",
            "Background color",
            "Bottom color",
            "Ground plane",
            "Ground color",
            "Ground grid",
            "Soft ground shadow",
            "Opacity",
            "Reset display",
            // Chrome and dock.
            "X-ray comfort",
            "Object browser",
            "Property editor",
            "Body comfort",
            "Assistant",
            "Avatar",
            "Library",
            "History",
            "Pose",
            "Measurements",
            "Close",
            "Minimize to pill",
            "Re-pin · drop on dock",
            "Unpin · drag anywhere",
            "Keep docked",
            "Show the dock",
            "Collapse the dock to the icon rail",
            "Drop to dock",
            "Pinned",
            "Floating",
            "Re-pin",
            "Drag anywhere",
            "Icon rail",
            "No contact",
            "Drag to resize · double-click to reset",
            // Simulation states.
            "▶ Simulate",
            "▶ Simulate changes",
            "✓ Settled",
            "⏸ Pause",
            "▶ Sew and simulate",
            "Add or draft at least one piece to simulate",
            "No pieces",
            "Pattern edited",
            "Settling…",
            "At rest",
            "Paused",
            "Nothing to undo",
            "Nothing to redo",
            // Selection context.
            "New project",
            "No pieces yet",
            "Garment",
            "Piece",
            "Segment",
            "Bézier handle",
            "Seam",
            "Internal line",
            "Trim",
            "Comfort hotspot",
            // Workspace profiles.
            "Workspace profiles",
            "Save current as new",
            "Rename selected",
            "Duplicate selected",
            "Select a saved profile first",
            // Updates.
            "Check for updates…",
            "Updates",
            "Check automatically on startup",
            "Never",
            "Help › Check for updates… checks now. The check reads update.json from FashionCraft's releases; nothing about your projects is sent.",
            "FashionCraft update",
            "Checking for updates…",
            "Downloading and verifying the update…",
            "FashionCraft {} is available",
            "You have version {}.",
            "Release notes",
            "The ArtCraft launcher installs FashionCraft's updates: update it there.",
            "This copy is not updated in place: download the new version from the release page.",
            "Update and restart",
            "Open download page",
            "Skip this version",
            "Later",
            "Could not check for updates: {}",
            "Try again",
            "FashionCraft is up to date ({}).",
            "Save or discard your changes first: updating restarts FashionCraft.",
            "update.json lists no file for this installation",
            "The update stopped unexpectedly",
        ];
        let missing: Vec<_> = labels.iter().filter(|l| spanish(l).is_none()).collect();
        assert!(missing.is_empty(), "no Spanish for {missing:?}");
        assert_eq!(
            tr(Language::Spanish, "▶ Simulate changes"),
            "▶ Simular cambios"
        );
        assert_eq!(tr(Language::Spanish, "✓ Settled"), "✓ En reposo");
        assert_eq!(tr(Language::Spanish, "X-ray comfort"), "Rayos-X confort");
        let missing_portuguese: Vec<_> = labels
            .iter()
            .filter(|l| portuguese::portuguese(l).is_none())
            .collect();
        assert!(
            missing_portuguese.is_empty(),
            "no Portuguese for {missing_portuguese:?}"
        );
    }

    /// The status templates and the menu labels have Chinese names: a template in the
    /// template table, a label in the word table. Text added after the translation falls back
    /// to English until `scripts/zh_cn/fc_i18n_tools.py missing` lists it and it is translated,
    /// so the menu titles must all be there and the rest nearly all.
    #[test]
    fn status_templates_and_menu_labels_have_chinese_names() {
        let untranslated_templates: Vec<&str> = STATUS_TEMPLATES
            .iter()
            .map(|(template, _)| *template)
            .filter(|template| {
                !chinese::STATUS_TEMPLATES
                    .iter()
                    .any(|(en, zh)| en == template && zh != template)
            })
            .collect();
        assert!(
            untranslated_templates.len() * 20 <= STATUS_TEMPLATES.len(),
            "no Chinese for {untranslated_templates:?}"
        );
        let mut all = vec![];
        for (title, items) in MENUS {
            assert!(chinese::chinese(title).is_some(), "no Chinese for {title}");
            all.push(*title);
            labels(items, &mut all);
        }
        let untranslated: Vec<&str> = all
            .iter()
            .copied()
            .filter(|l| chinese::chinese(l).is_none())
            .collect();
        assert!(
            untranslated.len() * 20 <= all.len(),
            "no Chinese for {untranslated:?}"
        );
        for (english, chinese) in [
            ("Freeze", "冻结"),
            ("Undo", "撤销"),
            ("Preferences", "首选项"),
        ] {
            assert_eq!(tr(Language::Chinese, english), chinese);
        }
        assert_eq!(tr(Language::Chinese, "Something new"), "Something new");
    }

    /// Text drawn where no `Language` value is at hand follows the language shown on its
    /// thread, which is English until the preferences say otherwise.
    #[test]
    fn text_without_a_language_at_hand_follows_the_shown_language() {
        Language::show(Language::English);
        assert_eq!(tr_ui("Freeze"), "Freeze");
        Language::show(Language::Chinese);
        assert_eq!(tr_ui("Freeze"), "冻结");
        assert_eq!(tr_ui("Something new"), "Something new");
        Language::show(Language::Spanish);
        assert_eq!(tr_ui("Freeze"), "Congelar");
        Language::show(Language::Portuguese);
        assert_eq!(tr_ui("Freeze"), "Congelar");
        assert_eq!(tr_ui("Something new"), "Something new");
        Language::show(Language::English);
        assert_eq!(tr_ui("Freeze"), "Freeze");
    }

    /// The update notice speaks Spanish around its version numbers.
    #[test]
    fn the_update_notice_is_translated_around_its_versions() {
        Language::show(Language::Spanish);
        assert_eq!(
            trf!("FashionCraft {} is available", "0.2.7"),
            "FashionCraft 0.2.7 está disponible"
        );
        assert_eq!(tr_ui("Check for updates…"), "Buscar actualizaciones…");
        Language::show(Language::Portuguese);
        assert_eq!(
            trf!("FashionCraft {} is available", "0.2.7"),
            "O FashionCraft 0.2.7 está disponível"
        );
        Language::show(Language::English);
        assert_eq!(
            trf!("FashionCraft {} is available", "0.2.7"),
            "FashionCraft 0.2.7 is available"
        );
    }

    /// `trf!` writes its message as `format!` does, whatever its values.
    #[test]
    fn a_message_is_written_as_format_writes_it() {
        let pair = (3, 4);
        assert_eq!(trf!("{} and {}", pair.0, pair.1), "3 and 4");
        assert_eq!(trf!("{:.2} mm of {}", 1.5, "cloth"), "1.50 mm of cloth");
        assert_eq!(trf!("No value"), "No value");
        // A name in braces is the value, as in `format!`.
        let error = "E";
        assert_eq!(
            trf!("Final sample failed: {error}"),
            "Final sample failed: E"
        );
        let width = 2;
        assert_eq!(trf!("{width:.0} mm"), "2 mm");
    }

    #[test]
    fn grid_badge_and_board_controls_switch_cleanly_between_languages() {
        Language::show(Language::Chinese);
        assert_eq!(trf!("Grid {:.1} mm", 10.0), "网格 10.0 mm");
        Language::show(Language::Spanish);
        assert_eq!(trf!("Grid {:.1} mm", 10.0), "Rejilla 10.0 mm");
        assert_eq!(tr_ui("Board view"), "Vista del tablero");
        assert_eq!(tr_ui("Rotate -90°"), "Rotar -90°");
        assert_eq!(tr_ui("Fit all"), "Encajar todo");
        assert_eq!(tr_ui("Reset view"), "Restablecer vista");
        assert_eq!(tr_ui("Garment templates"), "Plantillas de prendas");
        assert_eq!(tr_ui("Import SVG patterns"), "Importar patrones SVG");
        Language::show(Language::English);
        assert_eq!(trf!("Grid {:.1} mm", 10.0), "Grid 10.0 mm");
    }

    #[test]
    fn locale_tags_map_to_supported_languages_and_require_chinese_font() {
        for tag in [
            "zh",
            "zh-CN",
            "zh_CN.UTF-8",
            "zh-SG",
            "zh_SG.UTF-8",
            "zh-Hans",
            "zh-Hans-CN",
            "zh-Hans-HK",
        ] {
            assert_eq!(
                Language::from_locale_tag(tag, true),
                Some(Language::Chinese),
                "{tag}"
            );
            assert_eq!(Language::from_locale_tag(tag, false), None, "{tag}");
        }
        for tag in [
            "zh-TW",
            "zh_TW.UTF-8",
            "zh-HK",
            "zh_HK@euro",
            "zh-MO",
            "zh-Hant",
            "zh-Hant-TW",
            "zh-Hant-CN",
        ] {
            assert_eq!(Language::from_locale_tag(tag, true), None, "{tag}");
            assert_eq!(Language::from_locale_tag(tag, false), None, "{tag}");
            assert_eq!(
                Language::from_locale_tags([tag], true),
                Language::English,
                "{tag}"
            );
        }
        for tag in ["es", "es-ES", "es_MX.UTF-8", "es-419"] {
            assert_eq!(
                Language::from_locale_tag(tag, false),
                Some(Language::Spanish),
                "{tag}"
            );
        }
        for tag in ["pt", "pt-BR", "pt_BR", "pt-PT", "pt_PT.UTF-8"] {
            assert_eq!(
                Language::from_locale_tag(tag, false),
                Some(Language::Portuguese),
                "{tag}"
            );
        }
        for tag in ["en", "en-US", "en_GB.UTF-8", "EN", "C", "POSIX", "C.UTF-8"] {
            assert_eq!(
                Language::from_locale_tag(tag, true),
                Some(Language::English),
                "{tag}"
            );
        }
        for tag in ["fr-FR", "ja-JP", "und", ""] {
            assert_eq!(Language::from_locale_tag(tag, true), None, "{tag}");
        }
        assert_eq!(
            Language::from_locale_tags(["fr_FR:zh_CN:en_US"], true),
            Language::Chinese
        );
        assert_eq!(
            Language::from_locale_tags(["zh_CN:es_ES"], false),
            Language::Spanish
        );
        assert_eq!(
            Language::from_locale_tags(["zh-TW:es_ES"], true),
            Language::Spanish
        );
        assert_eq!(
            Language::from_locale_tags(["C", "zh_CN.UTF-8"], true),
            Language::English
        );
        assert_eq!(
            Language::from_locale_tags(["C.UTF-8", "es_ES.UTF-8"], true),
            Language::English
        );
        assert_eq!(
            Language::from_locale_tags(["POSIX", "zh_CN"], true),
            Language::English
        );
        assert_eq!(
            Language::from_locale_tags(["C:zh_CN:en_US"], true),
            Language::English
        );
    }

    #[test]
    fn posix_and_macos_locale_precedence_honors_overrides_and_gui_order() {
        let pick = |tags: Vec<String>, zh_font: bool| {
            Language::from_locale_tags(tags.iter().map(String::as_str), zh_font)
        };
        // `LC_ALL=C` / `POSIX` / `C.UTF-8` forces English and ignores `LANGUAGE`, `LANG`, and OS.
        for c_tag in ["C", "POSIX", "C.UTF-8"] {
            let tags = collect_posix_locale_tags(
                Some(c_tag),
                Some("zh_CN:es_ES"),
                Some("zh_CN.UTF-8"),
                Some("es_ES.UTF-8"),
                vec!["zh-Hans-CN".into()],
                true,
            );
            assert_eq!(pick(tags, true), Language::English, "{c_tag}");
        }
        // Non-C `LC_ALL` is preferred, with `LANGUAGE` fallback if `LC_ALL` is unsupported.
        let lc_all_es = collect_posix_locale_tags(
            Some("es_ES.UTF-8"),
            Some("zh_CN"),
            None,
            Some("en_US.UTF-8"),
            vec!["zh-Hans-CN".into()],
            true,
        );
        assert_eq!(pick(lc_all_es, true), Language::Spanish);
        let lc_all_fr_fallback = collect_posix_locale_tags(
            Some("fr_FR.UTF-8"),
            Some("zh_CN:es_ES"),
            None,
            Some("en_US.UTF-8"),
            vec![],
            false,
        );
        assert_eq!(pick(lc_all_fr_fallback.clone(), true), Language::Chinese);
        assert_eq!(pick(lc_all_fr_fallback, false), Language::Spanish);

        // `LC_MESSAGES=C` forces English and ignores `LANGUAGE`.
        let lc_messages_c = collect_posix_locale_tags(
            None,
            Some("zh_CN:es_ES"),
            Some("C.UTF-8"),
            Some("es_ES.UTF-8"),
            vec!["zh-Hans-CN".into()],
            true,
        );
        assert_eq!(pick(lc_messages_c, true), Language::English);

        // Otherwise `LANGUAGE` overrides `LC_MESSAGES`.
        let language_over_messages = collect_posix_locale_tags(
            None,
            Some("es_ES:en_US"),
            Some("zh_CN.UTF-8"),
            Some("en_US.UTF-8"),
            vec![],
            false,
        );
        assert_eq!(pick(language_over_messages, true), Language::Spanish);

        // On macOS, System Settings languages take precedence over shell `LANG=en_US.UTF-8`,
        // while explicit `LC_MESSAGES` / `LANGUAGE` overrides both.
        let macos_gui_over_lang = collect_posix_locale_tags(
            None,
            None,
            None,
            Some("en_US.UTF-8"),
            vec!["zh-Hans-CN".into(), "en-US".into()],
            true,
        );
        assert_eq!(pick(macos_gui_over_lang, true), Language::Chinese);
        let macos_trad_falls_back = collect_posix_locale_tags(
            None,
            None,
            None,
            Some("en_US.UTF-8"),
            vec!["zh-Hant-TW".into(), "es-ES".into()],
            true,
        );
        assert_eq!(pick(macos_trad_falls_back, true), Language::Spanish);
        let macos_explicit_messages = collect_posix_locale_tags(
            None,
            None,
            Some("es_ES.UTF-8"),
            Some("en_US.UTF-8"),
            vec!["zh-Hans-CN".into()],
            true,
        );
        assert_eq!(pick(macos_explicit_messages, true), Language::Spanish);

        // On non-macOS Unix, `LANG` applies after `LC_MESSAGES`.
        let unix_lang =
            collect_posix_locale_tags(None, None, None, Some("es_ES.UTF-8"), vec![], false);
        assert_eq!(pick(unix_lang, true), Language::Spanish);
    }

    #[test]
    fn windows_ui_language_distinguishes_simplified_traditional_and_unsupported() {
        assert_eq!(windows_ui_language_tag(0x0409), Some("en"));
        assert_eq!(windows_ui_language_tag(0x0c0a), Some("es"));
        for simplified in [0x0004, 0x0804, 0x1004] {
            let tag = windows_ui_language_tag(simplified).unwrap();
            assert_eq!(tag, "zh-CN", "{simplified:#06x}");
            assert_eq!(Language::from_locale_tags([tag], true), Language::Chinese);
        }
        for traditional in [0x0404, 0x0c04, 0x1404] {
            let tag = windows_ui_language_tag(traditional).unwrap();
            assert_eq!(tag, "zh-Hant", "{traditional:#06x}");
            assert_eq!(Language::from_locale_tags([tag], true), Language::English);
        }
        for unsupported in [0x040c, 0x0411] {
            let tag = windows_ui_language_tag(unsupported).unwrap();
            assert_eq!(tag, "und", "{unsupported:#06x}");
            assert_eq!(Language::from_locale_tags([tag], true), Language::English);
        }
        assert_eq!(windows_ui_language_tag(0), None);
    }

    #[test]
    fn system_default_never_picks_chinese_without_font() {
        assert_ne!(Language::system_default(false), Language::Chinese);
    }

    #[test]
    fn polish_strings_and_single_page_print_status_translate_cleanly() {
        assert_eq!(
            status(Language::Spanish, "Patterns at 1:1 saved: 1 pages in a.svg"),
            "Patrones a 1:1 guardados: 1 página en a.svg"
        );
        assert_eq!(
            status(Language::Spanish, "Patterns at 1:1 saved: 4 pages in a.pdf"),
            "Patrones a 1:1 guardados: 4 páginas en a.pdf"
        );
        assert_eq!(
            tr(
                Language::Spanish,
                "Notch position must be inside the boundary"
            ),
            "La posición del piquete debe estar dentro del borde"
        );
        assert_eq!(
            tr(
                Language::Spanish,
                "Rotate mode · simulation paused · moved pieces keep their drape"
            ),
            "Modo rotar · simulación en pausa · las piezas movidas conservan su drapeado"
        );
        Language::show(Language::Spanish);
        assert_eq!(trf!("Export: {}", "/tmp/out"), "Exportación: /tmp/out");
        assert_eq!(trf!("Shared by {} pieces", 3), "Compartido por 3 piezas");
        assert_eq!(tr(Language::Spanish, "Close shape"), "Cerrar forma");
        assert_eq!(tr(Language::Spanish, "Rename…"), "Renombrar…");
        assert_eq!(tr(Language::Spanish, "Rename piece"), "Renombrar pieza");
        assert_eq!(
            status(
                Language::Spanish,
                "Internal shape created · Cut as a hole or sew in the inspector"
            ),
            "Forma interna creada · Recórtala como hueco o cósela en el inspector"
        );
        assert_eq!(
            status(Language::Spanish, "Piece name cannot be empty"),
            "El nombre de la pieza no puede estar vacío"
        );
        Language::show(Language::Chinese);
        assert_eq!(
            status(Language::Chinese, "Patterns at 1:1 saved: 1 pages in a.svg"),
            "1:1 纸样已保存：1 页，位于 a.svg"
        );
        assert_eq!(trf!("Export: {}", "/tmp/out"), "导出：/tmp/out");
        assert_eq!(trf!("Shared by {} pieces", 3), "由 3 个裁片共享");
        assert_eq!(tr(Language::Chinese, "Close shape"), "闭合形状");
        assert_eq!(tr(Language::Chinese, "Rename…"), "重命名…");
        assert_eq!(tr(Language::Chinese, "Rename piece"), "重命名裁片");
        Language::show(Language::English);
        assert_eq!(trf!("Export: {}", "/tmp/out"), "Export: /tmp/out");
    }

    #[test]
    fn fabric_piece_and_agent_status_display_localization() {
        use super::{Language, fabric_display_name, piece_display_name, status};

        // Piece display names: standard names translate; custom names stay verbatim.
        assert_eq!(piece_display_name(Language::English, "front"), "front");
        assert_eq!(piece_display_name(Language::Spanish, "front"), "delantero");
        assert_eq!(piece_display_name(Language::Spanish, "BACK"), "ESPALDA");
        assert_eq!(
            piece_display_name(Language::Spanish, "bodice-front-left"),
            "cuerpo delantero izquierdo"
        );
        assert_eq!(
            piece_display_name(Language::Spanish, "front 2"),
            "delantero 2"
        );
        assert_eq!(
            piece_display_name(Language::Spanish, "Copy of front"),
            "Copia de delantero"
        );
        assert_eq!(
            piece_display_name(Language::Spanish, "Right Front Custom"),
            "Right Front Custom"
        );
        assert_eq!(piece_display_name(Language::Chinese, "front"), "前片");
        assert_eq!(piece_display_name(Language::Chinese, "BACK"), "后片");
        assert_eq!(
            piece_display_name(Language::Chinese, "bodice-front-left"),
            "左前衣身"
        );
        assert_eq!(piece_display_name(Language::Chinese, "front 2"), "前片 2");
        assert_eq!(
            piece_display_name(Language::Chinese, "Copy of front"),
            "副本：前片"
        );
        assert_eq!(
            piece_display_name(Language::Chinese, "Right Front Custom"),
            "Right Front Custom"
        );

        // Fabric display names: approx suffix + concise isolated piece labels.
        assert_eq!(
            fabric_display_name(Language::English, "Light woven cotton (approx.)"),
            "Light woven cotton (approx.)"
        );
        assert_eq!(
            fabric_display_name(Language::Spanish, "Light woven cotton (approx.)"),
            "Algodón ligero (aprox.)"
        );
        assert_eq!(
            fabric_display_name(Language::Chinese, "Light woven cotton (approx.)"),
            "轻薄机织棉布（约）"
        );
        assert_eq!(
            fabric_display_name(
                Language::English,
                "Light woven cotton (approx.) (Right Front Custom)"
            ),
            "Right Front Custom · Light woven cotton (approx.)"
        );
        assert_eq!(
            fabric_display_name(
                Language::Spanish,
                "Light woven cotton (approx.) (Right Front Custom)"
            ),
            "Right Front Custom · Algodón ligero (aprox.)"
        );
        assert_eq!(
            fabric_display_name(
                Language::Chinese,
                "Light woven cotton (approx.) (front right)"
            ),
            "右前片 · 轻薄机织棉布（约）"
        );
        assert_eq!(
            fabric_display_name(Language::Spanish, "Denim (sleeve left)"),
            "manga izquierda · Denim"
        );

        // AI agent status templates & tool names.
        assert_eq!(
            status(Language::Spanish, "AI agent (MCP): screenshot"),
            "Agente de IA (MCP): captura de pantalla"
        );
        assert_eq!(
            status(Language::Spanish, "AI agent (Assistant): simulate"),
            "Agente de IA (Asistente): simular"
        );
        assert_eq!(
            status(Language::Spanish, "AI agents could not start: busy"),
            "No se pudieron iniciar los agentes de IA: busy"
        );
        assert_eq!(
            status(Language::Chinese, "AI agent (MCP): screenshot"),
            "AI 智能体（MCP）：截图"
        );
        assert_eq!(
            status(Language::Chinese, "AI agent (Assistant): simulate"),
            "AI 智能体（助手）：模拟"
        );
        assert_eq!(
            status(Language::Chinese, "AI agents could not start: busy"),
            "无法启动 AI 智能体：busy"
        );
        assert_eq!(
            status(
                Language::Spanish,
                "OGC separation is numerically unresolved; state unchanged. Inspect or rearrange the touching region"
            ),
            "La separación OGC no se ha podido resolver numéricamente; el estado no ha cambiado. Inspecciona o recoloca la zona en contacto"
        );
        assert_eq!(
            status(
                Language::Spanish,
                "OGC initial touching/coplanar features: separation must be positive (collar-upper, bodice-front-right)"
            ),
            "Elementos OGC inicialmente en contacto o coplanares: la separación debe ser positiva (cuello superior, cuerpo delantero derecho)"
        );
        assert_eq!(
            status(
                Language::Chinese,
                "OGC separation is numerically unresolved; state unchanged. Inspect or rearrange the touching region"
            ),
            "OGC 分离在数值上未收敛，状态未更改。请检查或重新排布接触区域"
        );
        assert_eq!(
            super::seam_display_name(Language::English, "shoulder-right"),
            "shoulder-right"
        );
        assert_eq!(
            super::seam_display_name(Language::Spanish, "shoulder-right"),
            "Hombro derecho"
        );
        assert_eq!(
            super::seam_display_name(Language::Spanish, "collar-stand-attach"),
            "Unión del pie de cuello"
        );
        assert_eq!(
            super::seam_display_name(Language::Spanish, "seam-2"),
            "Costura 2"
        );
        assert_eq!(
            super::seam_display_name(Language::Spanish, "custom-mi-costura"),
            "custom-mi-costura"
        );
        assert_eq!(
            super::seam_display_name(Language::Chinese, "shoulder-right"),
            "右肩缝"
        );
        assert_eq!(
            super::seam_display_name(Language::Chinese, "seam-2"),
            "缝线 2"
        );
        assert_eq!(
            super::seam_display_name(Language::Spanish, "seam_1"),
            "Costura 1"
        );
        assert_eq!(
            super::seam_display_name(Language::Chinese, "seam_1"),
            "缝线 1"
        );

        assert_eq!(
            super::boundary_display_name(Language::English, "shoulder-right"),
            "shoulder-right"
        );
        assert_eq!(
            super::boundary_display_name(Language::Spanish, "shoulder-right"),
            "hombro derecho"
        );
        assert_eq!(
            super::boundary_display_name(Language::Spanish, "side-right"),
            "costado derecho"
        );
        assert_eq!(
            super::boundary_display_name(Language::Spanish, "hem"),
            "bajo"
        );
        assert_eq!(
            super::boundary_display_name(Language::Spanish, "top"),
            "borde superior"
        );
        assert_eq!(
            super::boundary_display_name(Language::Spanish, "lapel-gorge-left"),
            "escote de solapa izquierdo"
        );
        assert_eq!(
            super::boundary_display_name(Language::Spanish, "attach-back-l1"),
            "unión espalda izq. 1"
        );
        assert_eq!(
            super::boundary_display_name(Language::Chinese, "shoulder-right"),
            "右肩缝"
        );
        assert_eq!(
            super::boundary_display_name(Language::Chinese, "hem"),
            "下摆"
        );
        assert_eq!(
            super::boundary_display_name(Language::Chinese, "top"),
            "上边"
        );
        assert_eq!(
            super::boundary_display_name(Language::Chinese, "lapel-gorge-left"),
            "左驳头串口线"
        );
        assert_eq!(
            super::boundary_display_name(Language::Chinese, "attach-back-l1"),
            "后领拼接边 左 1"
        );
        assert_eq!(
            super::boundary_display_name(Language::Spanish, "my_custom_edge"),
            "my_custom_edge"
        );
        assert_eq!(
            super::boundary_display_name(Language::Chinese, "my_custom_edge"),
            "my_custom_edge"
        );

        assert_eq!(
            status(Language::Spanish, "All 12 seams match within 1 mm"),
            "Las 12 costuras coinciden dentro de 1 mm"
        );
        assert_eq!(
            status(
                Language::Spanish,
                "2 of 12 seams could not be measured · see the audit"
            ),
            "2 de 12 costuras no pudieron medirse · consulta la revisión"
        );
        assert_eq!(
            status(
                Language::Spanish,
                "3 of 29 seams differ by more than 1 mm: Costura 1 +2.0 mm"
            ),
            "3 de 29 costuras difieren en más de 1 mm: Costura 1 +2.0 mm"
        );
        assert_eq!(
            status(Language::Chinese, "All 12 seams match within 1 mm"),
            "全部 12 条缝线都在 1 mm 内匹配"
        );
        assert_eq!(
            status(
                Language::Chinese,
                "3 of 29 seams differ by more than 1 mm: 缝线 1 +2.0 mm"
            ),
            "有 3 条缝线（共 29 条）相差超过 1 mm：缝线 1 +2.0 mm"
        );

        // v0.2.8 D1 UI labels, tooltips and hints (issues #43 and #48).
        for text in [
            "Selected pieces only",
            "Clone this fabric for the selected piece so other pieces keep their current look. Uncheck to update every piece sharing this fabric.",
            "Decorative zipper",
            "Decorative zipper along one selected edge",
            "Add a decorative zipper along one selected edge. For a working zipper, sew the two edges, select the seam, and enable Zipper in its properties.",
            "Topstitching and decorative zippers go along one selected segment. For a working zipper, sew the two edges, select the seam, and enable Zipper in its properties.",
            "Add a decorative 8 mm zipper 6 mm inside this single edge. For a working zipper, sew the two edges, select the seam, and enable Zipper in its properties.",
            "An outer contour edge cannot be deleted directly",
            "Select one seam in the seam list to delete it",
            "Switch to Edit to delete the selected point",
            "Select one editable point to delete it",
            "Nothing to delete",
            "Texture (this piece only)",
            "Repeat and turn apply only to the selected piece",
        ] {
            assert_ne!(
                tr(Language::Spanish, text),
                text,
                "missing Spanish translation for {text:?}"
            );
            assert_ne!(
                tr(Language::Chinese, text),
                text,
                "missing Chinese translation for {text:?}"
            );
        }
    }

    #[test]
    fn hostile_a4_21_step4_strings_translated_in_en_es_zh() {
        for key in [
            "Select one seam in the seam list to delete it",
            "+ Add layer",
            "SELECTED SEAM",
            "2 · CLICK THE SECOND EDGE",
            "3 · CONFIRM SEAM",
            "Seams of this piece",
            "Delete this seam only",
            "Seam removed · drape preserved · Ctrl+Z to undo",
        ] {
            assert!(!key.is_empty());
            assert_eq!(tr(Language::English, key), key);
            let es = tr(Language::Spanish, key);
            assert!(!es.is_empty() && es != key, "untranslated ES: {key:?}");
            let zh = tr(Language::Chinese, key);
            assert!(
                !zh.is_empty() && zh != key && zh != es,
                "untranslated ZH: {key:?} -> {zh:?}"
            );
            assert!(
                zh.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "ZH lacks CJK chars for {key:?}: {zh:?}"
            );
        }
    }

    #[test]
    fn hostile_b4_20_step4_commands_and_ui_strings_translated_in_en_es_zh() {
        use fashioncraft::authoring::{Command, SpreadSide};
        use fashioncraft::garment::pleats::PleatKind;
        let commands = [
            Command::CutAndExtend {
                panel: "p".into(),
                line: "l".into(),
                at_start: true,
                edge: "e".into(),
                at_m: 0.1,
            },
            Command::OffsetAsLines {
                panel: "p".into(),
                path: Some("e".into()),
                count: 1,
                distance_m: 0.02,
                reverse: false,
                extend: false,
            },
            Command::PerpendicularLine {
                panel: "p".into(),
                path: "e".into(),
                at_m: 0.1,
                angle_degrees: 90.0,
                length_m: None,
                reverse: false,
            },
            Command::ExtendLine {
                panel: "p".into(),
                line: "l".into(),
                at_start: true,
            },
            Command::SplitLine {
                panel: "p".into(),
                line: "l".into(),
                point: 1,
            },
            Command::TrimLine {
                panel: "p".into(),
                line: "l".into(),
                segment: 0,
            },
            Command::AddPleats {
                panel: "p".into(),
                edge: "e".into(),
                count: 2,
                depth_m: 0.02,
                kind: PleatKind::Knife,
                tack: false,
            },
            Command::TackPleats {
                panel: "p".into(),
                group: "pleats_1".into(),
            },
            Command::CutAndSew {
                panel: "p".into(),
                line: "l".into(),
            },
            Command::SlashSpread {
                panel: "p".into(),
                line: "l".into(),
                degrees: 15.0,
                side: SpreadSide::Both,
            },
            Command::MergeAlongSeam { seam: "s".into() },
            Command::Unfold {
                panel: "p".into(),
                edge: "e".into(),
            },
            Command::ReplaceOutline {
                panel: "p".into(),
                line: "l".into(),
            },
        ];
        for cmd in &commands {
            let name = cmd.name();
            assert!(!name.is_empty());
            assert_eq!(tr(Language::English, name), name);
            let es = tr(Language::Spanish, name);
            assert!(
                !es.is_empty() && es != name,
                "untranslated ES cmd: {name:?}"
            );
            let zh = tr(Language::Chinese, name);
            assert!(
                !zh.is_empty() && zh != name && zh != es,
                "untranslated ZH cmd: {name:?} -> {zh:?}"
            );
            assert!(
                zh.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "ZH lacks CJK chars for cmd {name:?}: {zh:?}"
            );
        }
        for key in [
            "Cut and extend",
            "Extend line to outline",
            "Cut and extend: prolong the selected line to the outline and add a point there",
        ] {
            let es = tr(Language::Spanish, key);
            assert!(!es.is_empty() && es != key, "untranslated ES UI: {key:?}");
            let zh = tr(Language::Chinese, key);
            assert!(
                !zh.is_empty() && zh != key && zh != es,
                "untranslated ZH UI: {key:?} -> {zh:?}"
            );
            assert!(
                zh.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "ZH lacks CJK chars for UI {key:?}: {zh:?}"
            );
        }
        let sample_status = "Line prolonged to shoulder-right, with a new point there";
        let es_status = status(Language::Spanish, sample_status);
        let zh_status = status(Language::Chinese, sample_status);
        assert_ne!(es_status, sample_status);
        assert_ne!(zh_status, sample_status);
        assert!(
            !es_status.contains("shoulder-right"),
            "ES status did not localize edge name: {es_status}"
        );
        assert!(
            !zh_status.contains("shoulder-right")
                && zh_status
                    .chars()
                    .any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
            "ZH status did not localize edge name: {zh_status}"
        );
    }

    #[test]
    fn cs08b_degenerate_face_status_translates_in_en_es_zh() {
        use fashioncraft::{
            garment::{CompiledGarment, template::PanelRange},
            model::{Material, Mesh, State, Triangle},
            vbd::{VbdSettings, VbdSolver},
        };
        use glam::{DMat2, DVec2, DVec3};
        use std::{
            collections::{BTreeMap, BTreeSet},
            sync::Arc,
        };

        // Trigger the actual Commit 2 pre-commit refusal message from VbdSolver::step!
        let (base_m, height_m) = (0.0127, 0.00244);
        let uv = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(base_m, 0.0),
            DVec2::new(0.5 * base_m, height_m),
        ];
        let x = vec![
            DVec3::new(0.0, 0.0, 0.0),
            DVec3::new(base_m, 0.0, 0.0),
            DVec3::new(0.5 * base_m, height_m, 0.0),
        ];
        let dm = DMat2::from_cols(uv[1] - uv[0], uv[2] - uv[0]);
        let area = 0.5 * dm.determinant().abs();
        let mat = Material::default();
        let mass = area * mat.density / 3.0;
        let mut boundaries = BTreeMap::new();
        boundaries.insert("base".into(), vec![0, 1]);
        boundaries.insert("right".into(), vec![1, 2]);
        boundaries.insert("left".into(), vec![2, 0]);
        let g = Arc::new(CompiledGarment {
            mesh: Mesh {
                uv: uv.clone(),
                triangles: vec![Triangle {
                    vertices: [0, 1, 2],
                    rest: [uv[0], uv[1], uv[2]],
                    inv_dm: dm.inverse(),
                    area,
                    material: 0,
                }],
                hinges: vec![],
                rest_area: vec![area / 3.0; 3],
                masses: vec![mass; 3],
                pins: vec![None; 3],
            },
            initial_state: State {
                x: x.clone(),
                v: vec![DVec3::ZERO; 3],
                time: 0.0,
            },
            arrangement_positions: x,
            legacy_pins: vec![None; 3],
            authored_holds: vec![false; 3],
            inert: vec![false; 3],
            layers: vec![],
            solid: vec![],
            pressure: vec![],
            lines: vec![],
            materials: vec![mat],
            vertex_material: vec![0; 3],
            seams: vec![],
            junction_vertices: BTreeSet::new(),
            extra_seam_exclusions: vec![],
            panels: vec![PanelRange {
                id: "sleeve-left".into(),
                vertices: 0..3,
                triangles: 0..1,
                material: 0,
                boundaries,
            }],
            warnings: vec![],
        });
        let mut state = g.initial_state.clone();
        let dt = 1.0 / 256.0;
        state.v[2] = DVec3::new(0.0, -height_m / dt, 0.0);
        let mut solver = VbdSolver::new(g, None, &state).unwrap();
        let settings = VbdSettings {
            dt,
            iterations: 16,
            damping: 0.0,
            gravity: DVec3::ZERO,
            max_substeps: 1,
            ..Default::default()
        };
        let en_err = solver
            .step(&mut state, &settings, None)
            .expect_err("must refuse collapsed face");

        assert_eq!(status(Language::English, &en_err).as_ref(), en_err);
        let es = status(Language::Spanish, &en_err);
        let zh = status(Language::Chinese, &en_err);
        assert!(
            !es.is_empty() && es.as_ref() != en_err,
            "Spanish status fell back to English for: {en_err:?}"
        );
        assert!(
            !zh.is_empty() && zh.as_ref() != en_err && zh != es,
            "Chinese status fell back to English for: {en_err:?} -> {zh:?}"
        );
        assert!(
            zh.chars().any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch)),
            "Chinese status lacks CJK characters: {zh:?}"
        );
    }

    #[test]
    fn superimpose_status_lines_translate_whole_in_es_zh_and_pt() {
        use super::super::activation_ui::superimpose_status;
        let english_words = [
            "laid", "pieces", "piece", "simulate", "brought", "seam", "sewn", "turned", "open",
        ];
        for over in [true, false] {
            for (moved, not_brought) in [
                (1, [0, 0, 0]),
                (3, [0, 0, 0]),
                (1, [1, 0, 0]),
                (2, [0, 1, 0]),
                (2, [0, 0, 1]),
                (5, [1, 2, 2]),
            ] {
                let en = superimpose_status(moved, over, not_brought);
                assert_eq!(status(Language::English, &en).as_ref(), en);
                for language in [Language::Spanish, Language::Chinese, Language::Portuguese] {
                    let out = status(language, &en);
                    let left: Vec<_> = english_words
                        .iter()
                        .filter(|w| out.split(|c: char| !c.is_alphabetic()).any(|t| t == **w))
                        .collect();
                    assert!(
                        left.is_empty(),
                        "{language:?}: {en:?} -> {out:?} keeps {left:?}"
                    );
                    assert_eq!(
                        out.matches(" · ").count(),
                        en.matches(" · ").count(),
                        "{language:?}: {out:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn l1_cloth_safety_refusal_strings_translate_in_en_es_zh() {
        let cases = [
            "Non-finite VBD local energy, gradient, or Hessian; state unchanged",
            "Non-finite GPU VBD local energy, gradient, or Hessian; state unchanged (vertex 0)",
            "Non-finite GPU VBD local energy, gradient, or Hessian; state unchanged (vertex 17)",
            "GPU VBD hit singular contact/bending sentinel; state unchanged (vertex 0)",
            "GPU VBD hit singular contact/bending sentinel; state unchanged (vertex 17)",
        ];
        for en in cases {
            assert_eq!(status(Language::English, en).as_ref(), en);
            let es = status(Language::Spanish, en);
            let zh = status(Language::Chinese, en);
            assert!(
                !es.is_empty() && es.as_ref() != en && !es.contains("vertex "),
                "Spanish refusal fallback or unlocalized vertex label for {en:?} -> {es:?}"
            );
            assert!(
                !zh.is_empty()
                    && zh.as_ref() != en
                    && zh != es
                    && !zh.contains("vertex ")
                    && zh.chars().any(|ch| ('\u{4e00}'..='\u{9fff}').contains(&ch)),
                "Chinese refusal fallback or unlocalized vertex label for {en:?} -> {zh:?}"
            );
            if let Some(idx) = en
                .strip_suffix(')')
                .and_then(|s| s.rsplit_once("(vertex "))
                .map(|(_, n)| n)
            {
                assert!(
                    es.contains(&format!("(vértice {idx})")),
                    "Spanish missing vertex index {idx}: {es:?}"
                );
                assert!(
                    zh.contains(&format!("（顶点 {idx}）")),
                    "Chinese missing vertex index {idx}: {zh:?}"
                );
            }

            // Also verify recursive archived-seam notice suffix peel preserves both translations.
            let with_notice = format!("{en} · 1 stored seam of archived pieces was removed");
            assert_eq!(
                status(Language::English, &with_notice).as_ref(),
                with_notice
            );
            let es_n = status(Language::Spanish, &with_notice);
            let zh_n = status(Language::Chinese, &with_notice);
            assert!(
                es_n.starts_with(es.as_ref()) && !es_n.contains("stored seam"),
                "Spanish suffix peel failed for {with_notice:?} -> {es_n:?}"
            );
            assert!(
                zh_n.starts_with(zh.as_ref()) && !zh_n.contains("stored seam"),
                "Chinese suffix peel failed for {with_notice:?} -> {zh_n:?}"
            );
        }
    }
}
