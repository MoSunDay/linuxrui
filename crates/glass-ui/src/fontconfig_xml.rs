//! Pure Fontconfig XML profile generation (`64-m0-macos-cjk.conf`)
//! binding UI, CJK fallback, monospace, and Wayfire `M0 Title` families.

/// Generate the user Fontconfig profile binding `sans-serif`, `system-ui`,
/// `monospace`, `M0 Title`, and the chosen UI family to `(ui, cjk, mono)`.
pub fn build_fontconfig_xml(ui_family: &str, cjk_family: &str, mono_family: &str) -> String {
    let ui = xml_escape(ui_family.trim());
    let cjk = xml_escape(cjk_family.trim());
    let mono = xml_escape(mono_family.trim());

    let mut ui_chain = Vec::new();
    push_unique(&mut ui_chain, &ui);
    push_unique(&mut ui_chain, &cjk);
    push_unique(&mut ui_chain, "Noto Sans CJK SC");
    push_unique(&mut ui_chain, "Noto Sans");

    let mut mono_chain = Vec::new();
    push_unique(&mut mono_chain, &mono);
    push_unique(&mut mono_chain, "Noto Sans Mono CJK SC");
    push_unique(&mut mono_chain, &cjk);
    push_unique(&mut mono_chain, "DejaVu Sans Mono");

    let ui_block = render_prefer(&ui_chain);
    let mono_block = render_prefer(&mono_chain);

    let mut out = String::from(
        "<?xml version=\"1.0\"?>\n\
         <!DOCTYPE fontconfig SYSTEM \"urn:fontconfig:fonts.dtd\">\n\
         <!-- Managed by m0-shell unified typography sync -->\n\
         <fontconfig>\n\
           <match target=\"font\">\n\
             <edit name=\"antialias\" mode=\"assign\"><bool>true</bool></edit>\n\
             <edit name=\"hinting\" mode=\"assign\"><bool>true</bool></edit>\n\
             <edit name=\"hintstyle\" mode=\"assign\"><const>hintslight</const></edit>\n\
             <edit name=\"autohint\" mode=\"assign\"><bool>false</bool></edit>\n\
             <edit name=\"lcdfilter\" mode=\"assign\"><const>lcddefault</const></edit>\n\
           </match>\n\n",
    );

    for alias in ["PingFang SC", "sans-serif", "system-ui"] {
        out.push_str(&format!(
            "  <alias>\n    <family>{alias}</family>\n    <prefer>\n{ui_block}    </prefer>\n  </alias>\n\n"
        ));
    }
    if !matches!(
        ui_family.trim(),
        "" | "PingFang SC" | "sans-serif" | "system-ui" | "monospace" | "M0 Title"
    ) {
        out.push_str(&format!(
            "  <alias>\n    <family>{ui}</family>\n    <prefer>\n{ui_block}    </prefer>\n  </alias>\n\n"
        ));
    }
    out.push_str(&format!(
        "  <alias>\n    <family>monospace</family>\n    <prefer>\n{mono_block}    </prefer>\n  </alias>\n\n"
    ));

    if cjk_family.contains("DemiLight") {
        out.push_str(
            "  <match target=\"pattern\">\n\
               <test name=\"weight\" compare=\"more_eq\"><const>medium</const></test>\n\
               <test name=\"family\" qual=\"any\"><string>Noto Sans CJK SC DemiLight</string></test>\n\
               <edit name=\"family\" mode=\"assign\" binding=\"same\"><string>Noto Sans CJK SC</string></edit>\n\
             </match>\n\n",
        );
    }

    out.push_str(&format!(
        "  <match target=\"pattern\">\n\
           <test name=\"family\" qual=\"any\"><string>M0 Title</string></test>\n\
           <edit name=\"pixelsize\" mode=\"assign\">\n\
             <times><name>pixelsize</name><double>0.56</double></times>\n\
           </edit>\n\
         </match>\n\n\
         <alias>\n\
           <family>M0 Title</family>\n\
           <prefer>\n\
         {ui_block}\
           </prefer>\n\
         </alias>\n\
         </fontconfig>\n"
    ));
    out
}

fn push_unique(out: &mut Vec<String>, item: &str) {
    if !item.is_empty() && !out.iter().any(|e| e.eq_ignore_ascii_case(item)) {
        out.push(item.to_string());
    }
}

fn render_prefer(families: &[String]) -> String {
    let mut s = String::new();
    for fam in families {
        s.push_str(&format!("      <family>{fam}</family>\n"));
    }
    s
}

fn xml_escape(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fontconfig_xml_binds_ui_cjk_and_mono_families() {
        let xml = build_fontconfig_xml(
            "Ubuntu Sans",
            "Noto Serif CJK SC",
            "Maple Mono Normal NF CN",
        );
        assert!(xml.contains("<family>Ubuntu Sans</family>"));
        assert!(xml.contains("<family>Noto Serif CJK SC</family>"));
        assert!(xml.contains("<family>Maple Mono Normal NF CN</family>"));
        assert!(xml.contains("<family>monospace</family>"));
        assert!(xml.contains("<family>M0 Title</family>"));
        assert!(!xml.contains("DemiLight"));
    }

    #[test]
    fn fontconfig_xml_escapes_special_chars_and_includes_demilight_promotion() {
        let xml = build_fontconfig_xml("A&B", "Noto Sans CJK SC DemiLight", "DejaVu Sans Mono");
        assert!(xml.contains("<family>A&amp;B</family>"));
        assert!(xml.contains("Noto Sans CJK SC DemiLight"));
        assert!(xml.contains("compare=\"more_eq\""));
    }
}
