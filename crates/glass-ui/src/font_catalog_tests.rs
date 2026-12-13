//! Unit tests for `font_catalog`.

use std::path::PathBuf;

use crate::font_catalog::{
    cycle_family, parse_cjk_families, parse_mono_families, parse_ui_families, select_best_font_file,
};

#[test]
fn parsers_filter_noise_and_keep_priority_order_and_current() {
    let ui = parse_ui_families(
        "Inter,Inter Black\nMathJax_Main\nNoto Sans Adlam\nNoto Sans\nUbuntu Sans\nCustomUI\n",
        "MyCustom",
    );
    assert_eq!(&ui[..4], &["MyCustom", "Inter", "Noto Sans", "Ubuntu Sans"]);
    assert!(ui.contains(&"CustomUI".to_string()));
    assert!(!ui
        .iter()
        .any(|f| f.contains("MathJax") || f.contains("Adlam") || f.contains("Black")));

    let cjk = parse_cjk_families(
        "Noto Sans CJK JP\nNoto Sans CJK SC\nNoto Sans CJK SC DemiLight\nNoto Sans CJK SC Black\nNoto Serif CJK SC\n",
        "Noto Sans CJK SC DemiLight",
    );
    assert_eq!(
        &cjk[..2],
        &["Noto Sans CJK SC DemiLight", "Noto Sans CJK SC"]
    );
    assert!(cjk.contains(&"Noto Serif CJK SC".to_string()));
    assert!(!cjk
        .iter()
        .any(|f| f.contains("CJK JP") || f.contains("Black")));

    let mono = parse_mono_families(
        "DejaVu Sans Mono\nMaple Mono Normal NF CN\nNoto Color Emoji\nUbuntu Mono\n",
        "DejaVu Sans Mono",
    );
    assert_eq!(&mono[..2], &["Maple Mono Normal NF CN", "DejaVu Sans Mono"]);
    assert!(!mono.iter().any(|f| f.contains("Emoji")));
}

#[test]
fn cycle_family_wraps_cleanly_in_both_directions() {
    let list = vec!["Inter".into(), "Noto Sans".into(), "Ubuntu".into()];
    assert_eq!(cycle_family(&list, "Inter", true), "Noto Sans");
    assert_eq!(cycle_family(&list, "Ubuntu", true), "Inter");
    assert_eq!(cycle_family(&list, "Inter", false), "Ubuntu");
    assert_eq!(cycle_family(&list, "Missing", true), "Inter");
    assert_eq!(cycle_family(&list, "Missing", false), "Ubuntu");
}

#[test]
fn select_best_font_file_distinguishes_demilight_and_regular_and_skips_type1() {
    let raw = "\
/usr/share/fonts/X11/Type1/foo.pfb\t80\tRegular\n\
/usr/share/fonts/opentype/noto/NotoSansCJK-DemiLight.ttc\t55\tDemiLight,Regular\n\
/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc\t80\tRegular\n\
/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc\t200\tBold\n";
    assert_eq!(
        select_best_font_file(raw, "Noto Sans CJK SC"),
        Some(PathBuf::from(
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc"
        ))
    );
    assert_eq!(
        select_best_font_file(raw, "Noto Sans CJK SC DemiLight"),
        Some(PathBuf::from(
            "/usr/share/fonts/opentype/noto/NotoSansCJK-DemiLight.ttc"
        ))
    );
}
