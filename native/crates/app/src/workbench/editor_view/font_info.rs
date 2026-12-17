//! fontInfo.ts `BareFontInfo._create` and fontInfoFromSettings.ts: the code editor's font family, size and line
//! height from `editor.fontFamily`, `editor.fontSize` and `editor.lineHeight`, scaled by the editor zoom, and its
//! weight from `editor.fontWeight`.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};

use gpui::{FontFallbacks, FontWeight, Window, font};

use super::EDITOR_FONT;
use crate::editor::OpenEditor;
use crate::workbench::Workbench;
use crate::workbench::editor_options::{FONT_FAMILY, FONT_SIZE, FONT_WEIGHT, LINE_HEIGHT};

/// fontInfo.ts `GOLDEN_LINE_HEIGHT_RATIO`.
const GOLDEN_LINE_HEIGHT_RATIO: f32 = if cfg!(target_os = "macos") { 1.5 } else { 1.35 };
/// fontInfo.ts `MINIMUM_LINE_HEIGHT`.
const MINIMUM_LINE_HEIGHT: f32 = 8.;

/// The font a code editor draws its text with, the zoom applied.
#[derive(Clone, Copy, PartialEq, Debug)]
pub(in crate::workbench) struct EditorFont {
    pub(in crate::workbench) family: &'static str,
    pub(in crate::workbench) weight: FontWeight,
    pub(in crate::workbench) size: f32,
    pub(in crate::workbench) line_height: f32,
}

impl Workbench {
    /// fontInfoFromSettings.ts `createBareFontInfoFromValidatedSettings` of `editor`'s options, with the editor zoom.
    pub(in crate::workbench) fn editor_font(&self, editor: &OpenEditor, window: &Window) -> EditorFont {
        let family = resolve_family(&self.editor_option(editor, &FONT_FAMILY), window);
        bare_font_info(family, self.editor_option(editor, &FONT_WEIGHT), self.editor_option(editor, &FONT_SIZE), self.editor_option(editor, &LINE_HEIGHT), self.editor_zoom.multiplier())
    }

    /// `editor_font` outside a code editor: no language override.
    pub(in crate::workbench) fn global_editor_font(&self, window: &Window) -> EditorFont {
        let family = resolve_family(&self.global_editor_option(&FONT_FAMILY), window);
        bare_font_info(family, self.global_editor_option(&FONT_WEIGHT), self.global_editor_option(&FONT_SIZE), self.global_editor_option(&LINE_HEIGHT), self.editor_zoom.multiplier())
    }

    /// `editor_font_info`'s size without its family lookup (a lock and the option's `String`): the em of the
    /// decorations, read once per inlay hint, color box or code lens.
    pub(in crate::workbench) fn editor_font_size(&self, editor: &OpenEditor) -> f32 {
        self.editor_option(editor, &FONT_SIZE) * self.editor_zoom.multiplier()
    }

    /// `editor_font_size` of the active code editor, else the configuration's.
    pub(in crate::workbench) fn active_editor_font_size(&self) -> f32 {
        self.active_editor_option(&FONT_SIZE) * self.editor_zoom.multiplier()
    }

    /// `editor_font`'s family where the editor's text resolved it, for the parts drawn inside it.
    pub(in crate::workbench) fn editor_font_family(&self, editor: &OpenEditor) -> &'static str {
        RESOLVED.lock().unwrap().get(&self.editor_option(editor, &FONT_FAMILY)).copied().unwrap_or(EDITOR_FONT)
    }

    /// `editor_font` as the editor's text resolved it: the font info of the widgets drawn over a code editor.
    pub(in crate::workbench) fn editor_font_info(&self, editor: &OpenEditor) -> EditorFont {
        bare_font_info(self.editor_font_family(editor), self.editor_option(editor, &FONT_WEIGHT), self.editor_option(editor, &FONT_SIZE), self.editor_option(editor, &LINE_HEIGHT), self.editor_zoom.multiplier())
    }

    /// `editor_font_info` of the active code editor, else `global_editor_font_info`.
    pub(in crate::workbench) fn active_editor_font_info(&self) -> EditorFont {
        match self.editors.active() {
            Some(editor) => self.editor_font_info(editor),
            None => self.global_editor_font_info(),
        }
    }

    /// `global_editor_font` as an editor resolved it, else in the port's editor font: the font info of the views
    /// that read the `editor` configuration (`createBareFontInfoFromRawSettings`).
    pub(in crate::workbench) fn global_editor_font_info(&self) -> EditorFont {
        let family = RESOLVED.lock().unwrap().get(&self.global_editor_option(&FONT_FAMILY)).copied().unwrap_or(EDITOR_FONT);
        bare_font_info(family, self.global_editor_option(&FONT_WEIGHT), self.global_editor_option(&FONT_SIZE), self.global_editor_option(&LINE_HEIGHT), self.editor_zoom.multiplier())
    }
}

#[cfg(test)]
impl Workbench {
    /// For tests that measure in the editor's font: macOS's default Menlo 12px with 18px lines, on every platform
    /// (elsewhere upstream's default is 14px at a 1.35 ratio). `editor.lineHeight` 1.5 is a multiple of the size, so
    /// a test that changes `editor.fontSize` gets the same line height everywhere.
    pub(in crate::workbench) fn pin_editor_font(&mut self) {
        // `default_settings` has no user folder to write to: settings of a folder of the test's own.
        if !self.settings.lock().unwrap().user_home().exists() {
            let home = std::env::temp_dir().join(format!("code-gpui-{}-{}", crate::test_name(), std::process::id()));
            std::fs::create_dir_all(&home).unwrap();
            *self.settings.lock().unwrap() = config::service::Settings::load(config::registry::Registry::with_extensions(&[]), home, None);
        }
        self.update_setting("editor.fontFamily", serde_json::json!(EDITOR_FONT));
        self.update_setting("editor.fontSize", serde_json::json!(12));
        self.update_setting("editor.lineHeight", serde_json::json!(1.5));
        assert_eq!(self.global_editor_option(&LINE_HEIGHT), 1.5, "the settings take the pinned font");
    }
}

pub(in crate::workbench) fn bare_font_info(family: &'static str, weight: FontWeight, font_size: f32, line_height: f32, zoom: f32) -> EditorFont {
    let line_height = match line_height {
        0. => GOLDEN_LINE_HEIGHT_RATIO * font_size,
        height if height < MINIMUM_LINE_HEIGHT => height * font_size,
        height => height,
    };
    let line_height = line_height.round().max(MINIMUM_LINE_HEIGHT);
    EditorFont { family, weight, size: font_size * zoom, line_height: (line_height * zoom).trunc() }
}

/// A generic `monospace`, first installed wins: the Linux and Windows text systems match only installed family
/// names (rscode#269). Chromium's own: fontconfig's `monospace` on Linux, Consolas on Windows.
const MONOSPACE_FAMILIES: &[&str] = if cfg!(target_os = "linux") {
    LINUX_MONOSPACE_FAMILIES
} else if cfg!(target_os = "windows") {
    &["Consolas", "Courier New"]
} else {
    &[EDITOR_FONT]
};
const LINUX_MONOSPACE_FAMILIES: &[&str] = &["DejaVu Sans Mono", "Liberation Mono", "Noto Sans Mono", "Ubuntu Mono", "Droid Sans Mono"];

#[cfg(target_os = "linux")]
static LINUX_SYSTEM_MONOSPACE: std::sync::OnceLock<Option<&'static str>> = std::sync::OnceLock::new();

/// Probes fontconfig's `monospace` alias once on GPUI's background executor so main-thread font resolution never
/// runs subprocess I/O (rscode#1021), then updates the cache and refreshes open windows on the main thread.
#[cfg(target_os = "linux")]
pub(crate) fn warm_linux_monospace(cx: &mut gpui::App) {
    cx.spawn(async move |cx| {
        let family = cx.background_executor().spawn(async { probe_fontconfig_monospace().map(|name| intern(&name)) }).await;
        cx.update(|cx| {
            let _ = LINUX_SYSTEM_MONOSPACE.set(family);
            RESOLVED.lock().unwrap().clear();
            RESOLVED_WITH_FALLBACKS.lock().unwrap().clear();
            cx.refresh_windows();
        });
    })
    .detach();
}

#[cfg(target_os = "linux")]
fn probe_fontconfig_monospace() -> Option<String> {
    let output = std::process::Command::new("fc-match").args(["-f", "%{family}\n", "monospace"]).output().ok()?;
    if !output.status.success() {
        return None;
    }
    parse_fc_match_family(&String::from_utf8_lossy(&output.stdout))
}

/// First family name from `fc-match -f '%{family}\n' monospace` (a font can list comma-separated localized names).
#[cfg(any(target_os = "linux", test))]
fn parse_fc_match_family(output: &str) -> Option<String> {
    output.lines().next()?.split(',').map(str::trim).find(|name| !name.is_empty()).map(str::to_owned)
}

fn system_monospace() -> Option<&'static str> {
    #[cfg(target_os = "linux")]
    {
        LINUX_SYSTEM_MONOSPACE.get().copied().flatten()
    }
    #[cfg(not(target_os = "linux"))]
    {
        None
    }
}

fn monospace_families() -> Vec<&'static str> {
    if let Some(system) = system_monospace() {
        return std::iter::once(system).chain(LINUX_MONOSPACE_FAMILIES.iter().copied()).collect();
    }
    MONOSPACE_FAMILIES.to_vec()
}

/// The CSS `font-family` list's families in order, unquoted; the generic name `monospace` expanded to the `monospace` families.
fn font_family_candidates<'a>(list: &'a str, monospace: &'a [&'a str]) -> impl Iterator<Item = &'a str> {
    list.split(',').map(|name| name.trim().trim_matches(|quote| quote == '"' || quote == '\'').trim()).filter(|name| !name.is_empty()).flat_map(move |name| {
        let (expansion, own): (&[&str], _) = if name.eq_ignore_ascii_case("monospace") { (monospace, None) } else { (&[], Some(name)) };
        expansion.iter().copied().chain(own)
    })
}

/// Each `font-family` list resolved for editors (`editor.fontFamily`), to its first installed family.
static RESOLVED: LazyLock<Mutex<HashMap<String, &'static str>>> = LazyLock::new(Default::default);
/// Each `font-family` list resolved for the terminal (`terminal.integrated.fontFamily`), with its fallback chain.
static RESOLVED_WITH_FALLBACKS: LazyLock<Mutex<HashMap<String, (&'static str, Option<FontFallbacks>)>>> = LazyLock::new(Default::default);

fn installed_family(window: &Window, name: &str) -> Option<String> {
    // Every macOS ships Menlo: no lookup. Elsewhere it is probed like any other family.
    if cfg!(target_os = "macos") && name.eq_ignore_ascii_case(EDITOR_FONT) {
        return Some(EDITOR_FONT.to_owned());
    }
    let text_system = window.text_system();
    let font_id = text_system.resolve_font(&font(name.to_string()));
    let resolved = text_system.get_font_for_id(font_id)?;
    resolved.family.eq_ignore_ascii_case(name).then(|| resolved.family.to_string())
}

/// The first family of `list` the platform has, as the browser picks it, else `first_installed`'s fallback. Stops at
/// the first installed family so editors do not load extra fallback fonts.
pub(in crate::workbench) fn resolve_family(list: &str, window: &Window) -> &'static str {
    if let Some(family) = RESOLVED.lock().unwrap().get(list) {
        return family;
    }
    let monospace = monospace_families();
    let family = intern(&first_installed(list, &monospace, |name| installed_family(window, name)));
    RESOLVED.lock().unwrap().insert(list.to_string(), family);
    family
}

/// `resolve_family` along with any remaining explicitly listed installed families (and the Linux fontconfig alias when
/// `monospace` is listed) as `FontFallbacks` for per-glyph fallback in the terminal (rscode#1021).
pub(in crate::workbench) fn resolve_family_with_fallbacks(list: &str, window: &Window) -> (&'static str, Option<FontFallbacks>) {
    if let Some(resolved) = RESOLVED_WITH_FALLBACKS.lock().unwrap().get(list) {
        return resolved.clone();
    }
    let monospace = monospace_families();
    let system_alias: Vec<&str> = system_monospace().into_iter().collect();
    let (primary, rest) = resolve_families(list, &monospace, &system_alias, |name| installed_family(window, name));
    let primary = intern(&primary);
    let fallbacks = (!rest.is_empty()).then(|| FontFallbacks::from_fonts(rest));
    RESOLVED_WITH_FALLBACKS.lock().unwrap().insert(list.to_string(), (primary, fallbacks.clone()));
    (primary, fallbacks)
}

/// The first family of `list` that `installed` accepts, then of `monospace` (a list naming no installed font stays
/// monospaced, as terminal's `getFont` appends `monospace`), else the port's editor font.
fn first_installed(list: &str, monospace: &[&str], installed: impl Fn(&str) -> Option<String>) -> String {
    font_family_candidates(list, monospace).chain(monospace.iter().copied()).find_map(installed).unwrap_or_else(|| EDITOR_FONT.to_owned())
}

/// Resolves the primary family as `first_installed` does, then collects remaining installed families only from the
/// user's explicit list (expanding `monospace` only to `system_alias`, never to the hardcoded fallback list).
fn resolve_families(list: &str, monospace: &[&str], system_alias: &[&str], installed: impl Fn(&str) -> Option<String>) -> (String, Vec<String>) {
    let primary = first_installed(list, monospace, &installed);
    let mut fallbacks: Vec<String> = Vec::new();
    for candidate in font_family_candidates(list, system_alias) {
        if candidate.eq_ignore_ascii_case(&primary) || fallbacks.iter().any(|existing| existing.eq_ignore_ascii_case(candidate)) {
            continue;
        }
        if let Some(family) = installed(candidate)
            && !family.eq_ignore_ascii_case(&primary)
            && !fallbacks.iter().any(|existing| existing.eq_ignore_ascii_case(&family))
        {
            fallbacks.push(family);
        }
    }
    (primary, fallbacks)
}

fn intern(family: &str) -> &'static str {
    static FAMILIES: LazyLock<Mutex<Vec<&'static str>>> = LazyLock::new(Default::default);
    let mut families = FAMILIES.lock().unwrap();
    if let Some(interned) = families.iter().find(|interned| **interned == family) {
        return interned;
    }
    let interned: &'static str = Box::leak(family.to_owned().into_boxed_str());
    families.push(interned);
    interned
}

#[cfg(test)]
mod tests;
