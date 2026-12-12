//! i18n message catalog (T5.4): two languages (en, zh_CN) over a static
//! table, plus locale detection.
//!
//! Detection precedence: `$M0_LANG` override ("zh*" → zh_CN, "en*" → en,
//! anything else falls through), then the OS locale via `sys-locale`,
//! walked through the ICU4X UTS#35 fallback chain (`icu_locale_fallback`
//! with compiled data) to map e.g. `zh-Hant-TW` onto a supported
//! language. The catalog defaults to English — a two-language UI must
//! never fail to pick.

use icu_locale_core::Locale;
use icu_locale_fallback::LocaleFallbacker;

/// UI language. zh_CN covers Simplified Chinese (the only Chinese variant
/// the catalog ships); any Chinese tag resolves here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    ZhCn,
}

/// Every string the settings UI can show. Values must differ between
/// languages for every id — a unit test loops over [`all_ids`] to keep
/// the two tables from drifting apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsgId {
    Title,
    RowTheme,
    RowBlur,
    RowOpacity,
    RowCornerRadius,
    SectionFonts,
    RowFontFamily,
    RowFontCjk,
    RowFontMono,
    RowFontSize,
    RowHeight,
    RowPosition,
    RowHour12,
    RowAnimations,
    RowDisplay,
    RowAudio,
    RowNetwork,
    RowBluetooth,
    RowTaskManager,
    RowSave,
    RowQuit,
    ValueLight,
    ValueDark,
    ValueAuto,
    ValueTop,
    ValueBottom,
    ValueOn,
    ValueOff,
    ValueOpen,
    FooterHint,
    SavedFlash,
    DiagTitle,
    DiagCompositor,
    DiagConfig,
    DiagSchema,
    DiagSavedState,
    DiagStateClean,
    DiagStateUnsaved,
}

/// All catalog ids in row order (test/completeness helper).
#[allow(dead_code)] // checked by unit tests
pub fn all_ids() -> Vec<MsgId> {
    use MsgId as M;
    vec![
        M::Title,
        M::RowTheme,
        M::RowBlur,
        M::RowOpacity,
        M::RowCornerRadius,
        M::SectionFonts,
        M::RowFontFamily,
        M::RowFontCjk,
        M::RowFontMono,
        M::RowFontSize,
        M::RowHeight,
        M::RowPosition,
        M::RowHour12,
        M::RowAnimations,
        M::RowDisplay,
        M::RowAudio,
        M::RowNetwork,
        M::RowBluetooth,
        M::RowTaskManager,
        M::RowSave,
        M::RowQuit,
        M::ValueLight,
        M::ValueDark,
        M::ValueAuto,
        M::ValueTop,
        M::ValueBottom,
        M::ValueOn,
        M::ValueOff,
        M::ValueOpen,
        M::FooterHint,
        M::SavedFlash,
        M::DiagTitle,
        M::DiagCompositor,
        M::DiagConfig,
        M::DiagSchema,
        M::DiagSavedState,
        M::DiagStateClean,
        M::DiagStateUnsaved,
    ]
}

/// The localized string for an id.
pub fn t(lang: Lang, id: MsgId) -> &'static str {
    use Lang as L;
    use MsgId as M;
    match (lang, id) {
        // English ------------------------------------------------------
        (L::En, M::Title) => "Settings",
        (L::En, M::RowTheme) => "Theme",
        (L::En, M::RowBlur) => "Frosted glass blur",
        (L::En, M::RowOpacity) => "Frosted glass opacity",
        (L::En, M::RowCornerRadius) => "Corner radius",
        (L::En, M::SectionFonts) => "Fonts",
        (L::En, M::RowFontFamily) => "Interface font",
        (L::En, M::RowFontCjk) => "Chinese (CJK) font",
        (L::En, M::RowFontMono) => "Monospace font",
        (L::En, M::RowFontSize) => "Global font size",
        (L::En, M::RowHeight) => "Panel height",
        (L::En, M::RowPosition) => "Panel position",
        (L::En, M::RowHour12) => "12-hour clock",
        (L::En, M::RowAnimations) => "Animations",
        (L::En, M::RowDisplay) => "Display & monitors",
        (L::En, M::RowAudio) => "Sound mixer",
        (L::En, M::RowNetwork) => "Network settings",
        (L::En, M::RowBluetooth) => "Bluetooth devices",
        (L::En, M::RowTaskManager) => "Task manager",
        (L::En, M::RowSave) => "Save & Apply",
        (L::En, M::RowQuit) => "Quit",
        (L::En, M::ValueLight) => "Light",
        (L::En, M::ValueDark) => "Dark",
        (L::En, M::ValueAuto) => "Auto",
        (L::En, M::ValueTop) => "Top",
        (L::En, M::ValueBottom) => "Bottom",
        (L::En, M::ValueOn) => "On",
        (L::En, M::ValueOff) => "Off",
        (L::En, M::ValueOpen) => "Open ›",
        (L::En, M::FooterHint) => "Click or ←/→/Enter to edit · d: Diagnostics · Esc: Close",
        (L::En, M::SavedFlash) => "Saved",
        (L::En, M::DiagTitle) => "Diagnostics",
        (L::En, M::DiagCompositor) => "Compositor",
        (L::En, M::DiagConfig) => "Config",
        (L::En, M::DiagSchema) => "Schema",
        (L::En, M::DiagSavedState) => "State",
        (L::En, M::DiagStateClean) => "clean",
        (L::En, M::DiagStateUnsaved) => "unsaved",
        // 简体中文 ------------------------------------------------------
        (L::ZhCn, M::Title) => "桌面设置",
        (L::ZhCn, M::RowTheme) => "主题模式",
        (L::ZhCn, M::RowBlur) => "毛玻璃模糊",
        (L::ZhCn, M::RowOpacity) => "毛玻璃透明度",
        (L::ZhCn, M::RowCornerRadius) => "圆角半径",
        (L::ZhCn, M::SectionFonts) => "字体设置",
        (L::ZhCn, M::RowFontFamily) => "界面字体",
        (L::ZhCn, M::RowFontCjk) => "中文字体",
        (L::ZhCn, M::RowFontMono) => "等宽 / 终端字体",
        (L::ZhCn, M::RowFontSize) => "全局字体大小",
        (L::ZhCn, M::RowHeight) => "面板高度",
        (L::ZhCn, M::RowPosition) => "面板位置",
        (L::ZhCn, M::RowHour12) => "12 小时制",
        (L::ZhCn, M::RowAnimations) => "界面动画",
        (L::ZhCn, M::RowDisplay) => "显示器与多屏",
        (L::ZhCn, M::RowAudio) => "声音与音量",
        (L::ZhCn, M::RowNetwork) => "网络配置",
        (L::ZhCn, M::RowBluetooth) => "蓝牙设备",
        (L::ZhCn, M::RowTaskManager) => "任务管理器",
        (L::ZhCn, M::RowSave) => "保存并生效",
        (L::ZhCn, M::RowQuit) => "退出",
        (L::ZhCn, M::ValueLight) => "浅色",
        (L::ZhCn, M::ValueDark) => "深色",
        (L::ZhCn, M::ValueAuto) => "自动",
        (L::ZhCn, M::ValueTop) => "顶部",
        (L::ZhCn, M::ValueBottom) => "底部",
        (L::ZhCn, M::ValueOn) => "开",
        (L::ZhCn, M::ValueOff) => "关",
        (L::ZhCn, M::ValueOpen) => "打开 ›",
        (L::ZhCn, M::FooterHint) => "鼠标点击或 ←/→/Enter 修改 · d 诊断 · Esc 退出",
        (L::ZhCn, M::SavedFlash) => "已保存",
        (L::ZhCn, M::DiagTitle) => "诊断",
        (L::ZhCn, M::DiagCompositor) => "合成器",
        (L::ZhCn, M::DiagConfig) => "配置文件",
        (L::ZhCn, M::DiagSchema) => "架构版本",
        (L::ZhCn, M::DiagSavedState) => "状态",
        (L::ZhCn, M::DiagStateClean) => "已同步",
        (L::ZhCn, M::DiagStateUnsaved) => "有未保存修改",
    }
}

/// Stable log token for a language (`SETTINGS_START lang=...`).
pub fn lang_token(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "en",
        Lang::ZhCn => "zh-cn",
    }
}

/// Map a supported language subtag ("zh"/"en") to a catalog language.
fn supported(lang: &str) -> Option<Lang> {
    match lang {
        "zh" => Some(Lang::ZhCn),
        "en" => Some(Lang::En),
        _ => None,
    }
}

/// Parse an override value (`$M0_LANG`, `--lang`): "zh*" → zh_CN,
/// "en*" → en (case-insensitive, surrounding whitespace ignored);
/// anything else is not an override.
pub fn lang_from_override(value: &str) -> Option<Lang> {
    let lower = value.trim().to_ascii_lowercase();
    if lower.starts_with("zh") {
        Some(Lang::ZhCn)
    } else if lower.starts_with("en") {
        Some(Lang::En)
    } else {
        None
    }
}

/// Map a BCP-47-ish locale tag (POSIX underscores accepted) onto the
/// catalog via the ICU4X UTS#35 fallback chain, then — because the ICU
/// parents table may root an unsupported script branch at `und` — via
/// the primary language subtag (`zh-Hant-TW` → `zh`). `None` when no
/// supported language is reachable.
pub fn lang_from_locale_tag(tag: &str) -> Option<Lang> {
    let normalized = tag.trim().replace('_', "-");
    if normalized.is_empty() {
        return None;
    }
    let locale = Locale::try_from_str(&normalized).ok()?;
    // Primary mechanism: the compiled-data fallbacker walks
    // zh-Hans-CN → zh-Hans → zh → und (implied subtags normalized away),
    // so the first supported language in the chain wins.
    let fallbacker = LocaleFallbacker::new().for_config(Default::default());
    let mut iter = fallbacker.fallback_for(locale.clone().into());
    for _ in 0..8 {
        let current = iter.get();
        if current.language.is_unknown() {
            break;
        }
        if let Some(hit) = supported(current.language.as_str()) {
            return Some(hit);
        }
        iter.step();
    }
    // Secondary: the primary language subtag directly (see doc comment).
    supported(locale.id.language.as_str())
}

/// Pure decision core of [`detect_lang`], parameterized so the precedence
/// order is unit-testable without touching process state.
#[cfg_attr(not(test), allow(dead_code))]
pub fn resolve(override_value: Option<&str>, sys_tag: Option<&str>) -> Lang {
    resolve_with_language(override_value, sys_tag, None)
}

/// Like [`resolve`], also checking colon-separated GNU `$LANGUAGE` when
/// `sys_tag` is absent or unsupported (e.g. `LANG=C.UTF-8` + `LANGUAGE=zh_CN`).
pub fn resolve_with_language(
    override_value: Option<&str>,
    sys_tag: Option<&str>,
    language_list: Option<&str>,
) -> Lang {
    if let Some(lang) = override_value.and_then(lang_from_override) {
        return lang;
    }
    if let Some(lang) = sys_tag.and_then(lang_from_locale_tag) {
        return lang;
    }
    if let Some(language) = language_list {
        for part in language.split(':') {
            if let Some(lang) = lang_from_locale_tag(part) {
                return lang;
            }
        }
    }
    Lang::En
}

/// Detect the UI language: `$M0_LANG` overrides, else the OS locale,
/// else `$LANGUAGE` (handles `LANG=C.UTF-8` + `LANGUAGE=zh_CN`), else English.
pub fn detect_lang() -> Lang {
    let override_value = std::env::var("M0_LANG").ok();
    let sys_tag = sys_locale::get_locale();
    let language = std::env::var("LANGUAGE").ok();
    resolve_with_language(
        override_value.as_deref(),
        sys_tag.as_deref(),
        language.as_deref(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_id_differs_between_en_and_zh() {
        for id in all_ids() {
            assert_ne!(
                t(Lang::En, id),
                t(Lang::ZhCn, id),
                "catalog drift: {id:?} has identical en/zh strings"
            );
        }
    }

    #[test]
    fn override_values_parse_by_prefix() {
        assert_eq!(lang_from_override("zh"), Some(Lang::ZhCn));
        assert_eq!(lang_from_override("zh-CN"), Some(Lang::ZhCn));
        assert_eq!(lang_from_override(" ZH_HANT_TW "), Some(Lang::ZhCn));
        assert_eq!(lang_from_override("en"), Some(Lang::En));
        assert_eq!(lang_from_override("en_US.UTF-8"), Some(Lang::En));
        assert_eq!(lang_from_override("fr"), None);
        assert_eq!(lang_from_override(""), None);
    }

    #[test]
    fn locale_tags_resolve_through_the_fallback_chain() {
        assert_eq!(lang_from_locale_tag("en"), Some(Lang::En));
        assert_eq!(lang_from_locale_tag("en-US"), Some(Lang::En));
        assert_eq!(lang_from_locale_tag("en_US"), Some(Lang::En));
        assert_eq!(lang_from_locale_tag("zh"), Some(Lang::ZhCn));
        assert_eq!(lang_from_locale_tag("zh-CN"), Some(Lang::ZhCn));
        assert_eq!(lang_from_locale_tag("zh_CN"), Some(Lang::ZhCn));
        assert_eq!(lang_from_locale_tag("zh-Hans-CN"), Some(Lang::ZhCn));
        // Script variants stay Chinese even if the ICU parents chain roots
        // at und: the primary subtag (zh) answers.
        assert_eq!(lang_from_locale_tag("zh-Hant-TW"), Some(Lang::ZhCn));
        assert_eq!(lang_from_locale_tag("zh-SG"), Some(Lang::ZhCn));
    }

    #[test]
    fn unsupported_and_garbage_tags_do_not_match() {
        assert_eq!(lang_from_locale_tag("fr-FR"), None);
        assert_eq!(lang_from_locale_tag("ja-JP"), None);
        assert_eq!(lang_from_locale_tag("C"), None);
        assert_eq!(lang_from_locale_tag(""), None);
        assert_eq!(lang_from_locale_tag("   "), None);
        assert_eq!(lang_from_locale_tag("@@not-a-locale@@"), None);
    }

    #[test]
    fn override_wins_over_the_os_locale() {
        assert_eq!(resolve(Some("zh-CN"), Some("en_US")), Lang::ZhCn);
        assert_eq!(resolve(Some("en"), Some("zh-Hans-CN")), Lang::En);
        // An unparseable override falls through to the OS locale.
        assert_eq!(resolve(Some("fr"), Some("zh-Hans-CN")), Lang::ZhCn);
        assert_eq!(resolve(None, Some("en-GB")), Lang::En);
        assert_eq!(resolve(None, Some("zh-Hant-TW")), Lang::ZhCn);
        // Nothing parseable anywhere → English default.
        assert_eq!(resolve(None, None), Lang::En);
        assert_eq!(resolve(None, Some("fr-FR")), Lang::En);
    }

    #[test]
    fn m0_lang_env_override_drives_detect_lang() {
        // The only test that touches process env; M0_LANG wins regardless
        // of what LANG/LC_* hold, so no other test can race it.
        std::env::set_var("M0_LANG", "zh-CN");
        assert_eq!(detect_lang(), Lang::ZhCn);
        std::env::set_var("M0_LANG", "en_US");
        assert_eq!(detect_lang(), Lang::En);
        std::env::remove_var("M0_LANG");
    }

    #[test]
    fn lang_tokens_are_log_stable() {
        assert_eq!(lang_token(Lang::En), "en");
        assert_eq!(lang_token(Lang::ZhCn), "zh-cn");
    }
}
