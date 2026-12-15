//! What each key does in each input method.

use crate::InputMethod;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum HookKind {
    /// Horn on u and o, breve on a (Telex w).
    All,
    /// Horn on u and o only (VNI 7, VIQR + and *).
    HornOnly,
    /// Breve on a only (VNI 8, VIQR open parenthesis).
    BreveOnly,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Action {
    /// Set a tone; 0 removes the tone.
    Tone(u8),
    /// Circumflex on this ASCII vowel (`b'a'`, `b'e'`, `b'o'`), or `0` for any vowel.
    Roof(u8),
    Hook(HookKind),
    Stroke,
    /// Telex w: a hook if one fits, otherwise ư.
    TelexW,
    /// A key that stands for a fixed letter (Telex `[` `]`).
    MapLetter {
        base: u8,
        upper: bool,
    },
    /// VIQR backslash: the next key is typed literally.
    Escape,
    /// Alphabetic key with no input-method action.
    PlainLetter,
    /// Non-alphabetic boundary key with no input-method action.
    Boundary,
}

const TELEX_TABLE: [Action; 128] = build_telex_table(true);
const SIMPLE_TELEX_TABLE: [Action; 128] = build_telex_table(false);
const VNI_TABLE: [Action; 128] = build_vni_table();
const VIQR_TABLE: [Action; 128] = build_viqr_table();

const fn default_ascii_action(byte: u8) -> Action {
    if (byte >= b'a' && byte <= b'z') || (byte >= b'A' && byte <= b'Z') {
        Action::PlainLetter
    } else {
        Action::Boundary
    }
}

const fn build_telex_table(full: bool) -> [Action; 128] {
    let mut table = [Action::Boundary; 128];
    let mut byte = 0u8;
    while byte < 128 {
        let lower = if byte >= b'A' && byte <= b'Z' {
            byte + 32
        } else {
            byte
        };
        table[byte as usize] = match lower {
            b's' => Action::Tone(1),
            b'f' => Action::Tone(2),
            b'r' => Action::Tone(3),
            b'x' => Action::Tone(4),
            b'j' => Action::Tone(5),
            b'z' => Action::Tone(0),
            b'a' => Action::Roof(b'a'),
            b'e' => Action::Roof(b'e'),
            b'o' => Action::Roof(b'o'),
            b'd' => Action::Stroke,
            b'w' if full => Action::TelexW,
            b'w' => Action::Hook(HookKind::All),
            b'[' if full => Action::MapLetter {
                base: b'o',
                upper: false,
            },
            b'{' if full => Action::MapLetter {
                base: b'o',
                upper: true,
            },
            b']' if full => Action::MapLetter {
                base: b'u',
                upper: false,
            },
            b'}' if full => Action::MapLetter {
                base: b'u',
                upper: true,
            },
            _ => default_ascii_action(byte),
        };
        byte += 1;
    }
    table
}

const fn build_vni_table() -> [Action; 128] {
    let mut table = [Action::Boundary; 128];
    let mut byte = 0u8;
    while byte < 128 {
        table[byte as usize] = default_ascii_action(byte);
        byte += 1;
    }
    table[b'0' as usize] = Action::Tone(0);
    table[b'1' as usize] = Action::Tone(1);
    table[b'2' as usize] = Action::Tone(2);
    table[b'3' as usize] = Action::Tone(3);
    table[b'4' as usize] = Action::Tone(4);
    table[b'5' as usize] = Action::Tone(5);
    table[b'6' as usize] = Action::Roof(0);
    table[b'7' as usize] = Action::Hook(HookKind::HornOnly);
    table[b'8' as usize] = Action::Hook(HookKind::BreveOnly);
    table[b'9' as usize] = Action::Stroke;
    table
}

const fn build_viqr_table() -> [Action; 128] {
    let mut table = [Action::Boundary; 128];
    let mut byte = 0u8;
    while byte < 128 {
        table[byte as usize] = default_ascii_action(byte);
        byte += 1;
    }
    table[b'\'' as usize] = Action::Tone(1);
    table[b'`' as usize] = Action::Tone(2);
    table[b'?' as usize] = Action::Tone(3);
    table[b'~' as usize] = Action::Tone(4);
    table[b'.' as usize] = Action::Tone(5);
    table[b'^' as usize] = Action::Roof(0);
    table[b'+' as usize] = Action::Hook(HookKind::HornOnly);
    table[b'*' as usize] = Action::Hook(HookKind::HornOnly);
    table[b'(' as usize] = Action::Hook(HookKind::BreveOnly);
    table[b'd' as usize] = Action::Stroke;
    table[b'D' as usize] = Action::Stroke;
    table[b'\\' as usize] = Action::Escape;
    table
}

#[inline]
pub(crate) fn action_for(method: InputMethod, key: char) -> Action {
    let code = key as usize;
    if code < 128 {
        return match method {
            InputMethod::Telex => TELEX_TABLE[code],
            InputMethod::SimpleTelex => SIMPLE_TELEX_TABLE[code],
            InputMethod::Vni => VNI_TABLE[code],
            InputMethod::Viqr => VIQR_TABLE[code],
        };
    }
    if key.is_alphabetic() {
        Action::PlainLetter
    } else {
        Action::Boundary
    }
}
