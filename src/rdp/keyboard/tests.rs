use std::collections::BTreeMap;

use super::*;

fn stroke(code: u8, shift: bool, altgr: bool) -> Option<Stroke> {
    Some(Stroke { code, shift, altgr })
}

fn plain(code: u8) -> Option<Stroke> {
    stroke(code, false, false)
}

fn shifted(code: u8) -> Option<Stroke> {
    stroke(code, true, false)
}

fn altgr(code: u8) -> Option<Stroke> {
    stroke(code, false, true)
}

fn get(id: &str) -> &'static Layout {
    by_id(id).unwrap_or_else(|| panic!("falta {id}"))
}

#[test]
fn every_layout_is_consistent() {
    let mut ids = Vec::new();
    for layout in &LAYOUTS {
        assert!(!ids.contains(&layout.id), "{} repetida", layout.id);
        ids.push(layout.id);
        assert_eq!(by_id(layout.id), Some(layout));
        assert_eq!(from_klid(layout.klid), Detected::Known(layout));
        // Cada tecla aparece una vez y cada carácter sale de una sola.
        let mut codes = Vec::new();
        let mut chars: BTreeMap<char, u8> = BTreeMap::new();
        for (code, levels) in layout.keys {
            assert!(
                (0x02..=0x56).contains(code) && *code != 0x39,
                "{}: código {code:#x}",
                layout.id
            );
            assert!(!codes.contains(code), "{}: {code:#x} repetido", layout.id);
            codes.push(*code);
            for c in levels.iter().copied().filter(|c| *c != NO) {
                assert!(!c.is_control(), "{}: {c:?}", layout.id);
                if let Some(other) = chars.insert(c, *code) {
                    panic!("{}: {c:?} en {other:#x} y en {code:#x}", layout.id);
                }
                // Lo que devuelve la búsqueda es esta misma tecla.
                assert_eq!(layout.stroke(c).map(|s| s.code), Some(*code), "{c:?}");
            }
            // Una tecla de letra solo añade lo de AltGr.
            if layout
                .letters
                .rows()
                .iter()
                .any(|(row, first)| (*first..*first + row.len() as u8).contains(code))
            {
                assert_eq!(&levels[..2], &[NO, NO], "{}: {code:#x}", layout.id);
            }
        }
        // Todas las letras, en minúscula sin Mayús y en mayúscula con ella,
        // y cada una en una tecla distinta.
        let mut letters = Vec::new();
        for letter in 'a'..='z' {
            let lower = layout.stroke(letter).expect("letra");
            assert!(!lower.shift && !lower.altgr, "{}: {letter}", layout.id);
            assert!(!letters.contains(&lower.code), "{}: {letter}", layout.id);
            letters.push(lower.code);
            let upper = layout.stroke(letter.to_ascii_uppercase()).unwrap();
            assert_eq!((upper.code, upper.shift), (lower.code, true));
        }
        // Los dígitos tienen tecla en la fila de los números.
        for digit in '0'..='9' {
            let s = layout.stroke(digit).expect("dígito");
            assert!((0x02..=0x0B).contains(&s.code), "{}: {digit}", layout.id);
        }
        assert_eq!(layout.stroke(' '), plain(0x39));
        // Lo que sale de una tecla muerta (y lo que no está en ninguna
        // tecla) va como Unicode.
        for composed in ['ã', 'ô', 'ŵ', '😀'] {
            assert_eq!(layout.stroke(composed), None, "{}: {composed}", layout.id);
        }
        assert_eq!(layout.stroke('\0'), None);
    }
    assert!(by_id("").is_none() && by_id(AUTO).is_none());
}

#[test]
fn spanish_keys() {
    let es = get("es");
    assert_eq!(es.klid, 0x040A);
    assert_eq!(es.stroke('ñ'), plain(0x27));
    assert_eq!(es.stroke('Ñ'), shifted(0x27));
    assert_eq!(es.stroke('ç'), plain(0x2B));
    for (c, code) in [
        ('\\', 0x29),
        ('|', 0x02),
        ('@', 0x03),
        ('#', 0x04),
        ('¬', 0x07),
        ('€', 0x12),
        ('[', 0x1A),
        (']', 0x1B),
        ('{', 0x28),
        ('}', 0x2B),
    ] {
        assert_eq!(es.stroke(c), altgr(code), "{c}");
    }
    assert_eq!(es.stroke('-'), plain(0x35));
    assert_eq!(es.stroke('/'), shifted(0x08));
    assert_eq!(es.stroke('='), shifted(0x0B));
    assert_eq!(es.stroke('?'), shifted(0x0C));
    assert_eq!(es.stroke('<'), plain(0x56));
    assert_eq!(es.stroke('¿'), shifted(0x0D));
    // Teclas muertas: van como Unicode.
    for dead in ['´', '`', '^', '¨', '~', 'á', 'é', 'ü'] {
        assert_eq!(es.stroke(dead), None, "{dead}");
    }
    // Atajos: la tecla de la letra o del signo, sin AltGr.
    assert_eq!(es.key_for('z'), Some(0x2C));
    assert_eq!(es.key_for('-'), Some(0x35));
    assert_eq!(es.key_for('+'), Some(0x1B));
    assert_eq!(es.key_for('['), None);
}

#[test]
fn letters_move_on_azerty_and_qwertz() {
    let fr = get("fr");
    assert_eq!(fr.stroke('a'), plain(0x10));
    assert_eq!(fr.stroke('q'), plain(0x1E));
    assert_eq!(fr.stroke('z'), plain(0x11));
    assert_eq!(fr.stroke('w'), plain(0x2C));
    assert_eq!(fr.stroke('m'), plain(0x27));
    assert_eq!(fr.stroke(','), plain(0x32));
    assert_eq!(fr.stroke('1'), shifted(0x02));
    assert_eq!(fr.stroke('@'), altgr(0x0B));
    let de = get("de");
    assert_eq!(de.stroke('z'), plain(0x15));
    assert_eq!(de.stroke('y'), plain(0x2C));
    assert_eq!(de.stroke('@'), altgr(0x10));
    assert_eq!(de.stroke('ß'), plain(0x0C));
    assert_eq!(de.stroke('|'), altgr(0x56));
    let it = get("it");
    assert_eq!(it.stroke('{'), stroke(0x1A, true, true));
    assert_eq!(it.stroke('@'), altgr(0x27));
    let us = get("us");
    assert_eq!(us.stroke('@'), shifted(0x03));
    assert_eq!(us.stroke('|'), shifted(0x2B));
    assert_eq!(us.stroke('`'), plain(0x29));
    let gb = get("gb");
    assert_eq!(gb.stroke('@'), shifted(0x28));
    assert_eq!(gb.stroke('£'), shifted(0x04));
    assert_eq!(gb.stroke('\\'), plain(0x56));
    assert_eq!(gb.stroke('á'), altgr(0x1E));
}

#[test]
fn windows_layout_ids() {
    let known = |id| Detected::Known(get(id));
    assert_eq!(from_klid(0x0000_040A), known("es"));
    assert_eq!(from_klid(0x0000_080A), known("latam"));
    assert_eq!(from_klid(0x0000_0809), known("gb"));
    assert_eq!(from_klid(0x0000_0416), known("br"));
    // Variantes: la distribución base del catálogo.
    assert_eq!(from_klid(0x0002_0409), known("us"));
    assert_eq!(from_klid(0x0001_040A), known("es"));
    // Fuera del catálogo: se anuncia tal cual.
    assert_eq!(from_klid(0x0000_041D), Detected::Other(0x041D));
    assert_eq!(from_klid(0x0000_080C), Detected::Other(0x080C));
    // Un método de entrada: el idioma.
    assert_eq!(from_klid(0xE001_0411), Detected::Other(0x0411));
    assert_eq!(Detected::Other(0x41D).klid(), 0x41D);
    assert_eq!(Detected::Other(0x41D).layout(), None);
    assert!(Detected::Other(0x41D).describe().contains("0000041D"));
    assert_eq!(known("es").describe(), "Español (España)");
}

#[test]
fn xkb_and_system_files() {
    let known = |id| Some(Detected::Known(get(id)));
    assert_eq!(from_xkb("es", ""), known("es"));
    assert_eq!(from_xkb("es", "cat"), known("es"));
    assert_eq!(from_xkb("latam", ""), known("latam"));
    assert_eq!(from_xkb("us", "intl"), known("us"));
    assert_eq!(from_xkb("gb", "extd"), known("gb"));
    assert_eq!(from_xkb("fr", "oss"), known("fr"));
    assert_eq!(from_xkb("at", ""), known("de"));
    assert_eq!(from_xkb("ch", "fr"), Some(Detected::Other(0x100C)));
    assert_eq!(from_xkb("ch", ""), Some(Detected::Other(0x0807)));
    assert_eq!(from_xkb("se", ""), Some(Detected::Other(0x041D)));
    assert_eq!(from_xkb("klingon", ""), None);

    let query = "rules:      evdev\nmodel:      pc105\nlayout:     es,us\nvariant:    ,intl\n";
    assert_eq!(from_setxkbmap(query), known("es"));
    assert_eq!(from_setxkbmap("rules: evdev\n"), None);
    let localectl = "   System Locale: LANG=es_ES.UTF-8\n       VC Keymap: es\n      \
                     X11 Layout: latam\n";
    assert_eq!(from_localectl(localectl), known("latam"));
    assert_eq!(
        from_localectl("       VC Keymap: br-abnt2\n      X11 Layout: n/a\n"),
        known("br")
    );
    assert_eq!(from_console_keymap("la-latin1"), known("latam"));
    assert_eq!(from_console_keymap("uk"), known("gb"));
    assert_eq!(
        from_console_keymap("fr_CH-latin1"),
        Some(Detected::Other(0x100C))
    );
    assert_eq!(from_console_keymap("de-latin1-nodeadkeys"), known("de"));
    assert_eq!(
        from_debian_keyboard("XKBMODEL=\"pc105\"\nXKBLAYOUT=\"pt\"\nXKBVARIANT=\"\"\n"),
        known("pt")
    );
    assert_eq!(
        from_kxkbrc("[Layout]\nLayoutList=it,us\nUse=true\n"),
        known("it")
    );
    assert_eq!(
        from_gsettings("[('xkb', 'es'), ('xkb', 'us')]"),
        known("es")
    );
    assert_eq!(
        from_gsettings("[('ibus', 'mozc-jp'), ('xkb', 'fr+oss')]"),
        known("fr")
    );
    assert_eq!(from_gsettings("@a(ss) []"), None);
}

#[test]
fn locales_and_mac_input_sources() {
    let known = |id| Some(Detected::Known(get(id)));
    assert_eq!(from_locale("es_ES.UTF-8"), known("es"));
    assert_eq!(from_locale("es"), known("es"));
    assert_eq!(from_locale("es-MX"), known("latam"));
    assert_eq!(from_locale("es_AR.utf8"), known("latam"));
    assert_eq!(from_locale("ca_ES@valencia"), known("es"));
    assert_eq!(from_locale("en_GB.UTF-8"), known("gb"));
    assert_eq!(from_locale("en_US"), known("us"));
    assert_eq!(from_locale("pt_BR"), known("br"));
    assert_eq!(from_locale("pt_PT"), known("pt"));
    assert_eq!(from_locale("de_AT"), known("de"));
    assert_eq!(from_locale("fr_BE"), Some(Detected::Other(0x080C)));
    assert_eq!(from_locale("sv_SE"), Some(Detected::Other(0x041D)));
    for none in ["C", "POSIX", "", "C.UTF-8"] {
        assert_eq!(from_locale(none), None, "{none}");
    }

    assert_eq!(
        from_mac_source("com.apple.keylayout.Spanish-ISO"),
        known("es")
    );
    assert_eq!(from_mac_source("\"Spanish - ISO\""), known("es"));
    assert_eq!(
        from_mac_source("com.apple.keylayout.LatinAmerican"),
        known("latam")
    );
    assert_eq!(from_mac_source("com.apple.keylayout.ABC"), known("us"));
    assert_eq!(from_mac_source("\"U.S.\""), known("us"));
    assert_eq!(
        from_mac_source("com.apple.keylayout.British-PC"),
        known("gb")
    );
    assert_eq!(
        from_mac_source("com.apple.keylayout.Brazilian-Pro"),
        known("br")
    );
    assert_eq!(
        from_mac_source("com.apple.keylayout.SwissFrench"),
        Some(Detected::Other(0x100C))
    );
    assert_eq!(from_mac_source("com.apple.inputmethod.Kotoeri"), None);
}

#[test]
fn choices() {
    assert_eq!(effective_choice("", ""), AUTO);
    assert_eq!(effective_choice("", "es"), "es");
    assert_eq!(effective_choice("fr", "es"), "fr");
    assert_eq!(effective_choice(AUTO, "es"), AUTO);
    // Lo que no se entiende es como si no estuviera.
    assert_eq!(effective_choice("klingon", "de"), "de");
    assert_eq!(effective_choice("", "klingon"), AUTO);
    for (raw, kept) in [
        ("es", "es"),
        (AUTO, AUTO),
        ("", ""),
        ("x\ny", ""),
        ("ES", ""),
    ] {
        let mut choice = raw.to_string();
        sanitize_choice(&mut choice);
        assert_eq!(choice, kept, "{raw:?}");
    }
    let mut session = Session::default();
    assert_eq!(with_settings(&session, "it").rdp.keyboard, "it");
    session.rdp.keyboard = "br".into();
    assert_eq!(with_settings(&session, "it").rdp.keyboard, "br");
}
