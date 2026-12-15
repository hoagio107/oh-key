//! Vietnamese syllable tables, ported as facts about the language: which vowel
//! sequences exist, which consonants may start or end a syllable and which
//! vowel/final pairs are legal. Vowel sequences are written with the codes of
//! `letter::VOWEL_SEQUENCE_CODES` (A = â, B = ă, E = ê, O = ô, P = ơ, U = ư).
//!
//! The vowel sequence lists are expanded into lookup arrays at compile time, so
//! checking a word costs an array read instead of a long chain of comparisons.

pub(crate) const FINAL_C: u8 = 1;
pub(crate) const FINAL_CH: u8 = 2;
pub(crate) const FINAL_M: u8 = 4;
pub(crate) const FINAL_N: u8 = 8;
pub(crate) const FINAL_NG: u8 = 16;
pub(crate) const FINAL_NH: u8 = 32;
pub(crate) const FINAL_P: u8 = 64;
pub(crate) const FINAL_T: u8 = 128;
const ANY_FINAL: u8 = 255;

/// Finals that refuse the hỏi, ngã and huyền tones.
pub(crate) const STOP_FINALS: u8 = FINAL_C | FINAL_CH | FINAL_P | FINAL_T;

const NO_NG: u8 = FINAL_C | FINAL_CH | FINAL_M | FINAL_N | FINAL_NH | FINAL_P | FINAL_T;
const ROUND: u8 = FINAL_C | FINAL_M | FINAL_N | FINAL_NG | FINAL_P | FINAL_T;
const NO_P: u8 = FINAL_C | FINAL_M | FINAL_N | FINAL_NG | FINAL_T;

/// Vowel sequences that are words as they stand.
const COMPLETE_SEQUENCES: &[&[u8]] = &[
    b"a", b"A", b"B", b"e", b"E", b"i", b"o", b"O", b"P", b"u", b"U", b"y", b"iE", b"oa", b"oB",
    b"oe", b"ua", b"uA", b"uE", b"uO", b"uP", b"uy", b"UP", b"yE", b"uyE", b"ai", b"ao", b"au",
    b"ay", b"Au", b"Ay", b"eo", b"Eu", b"ia", b"iu", b"oi", b"Oi", b"Pi", b"ui", b"Ua", b"Ui",
    b"Uu", b"iEu", b"oai", b"oay", b"oeo", b"uAy", b"uOi", b"uya", b"uyu", b"UPi", b"UPu", b"yEu",
];

/// Intermediate forms that only become words once a mark is added.
const INCOMPLETE_SEQUENCES: &[&[u8]] = &[
    b"ie", b"ue", b"uo", b"Uo", b"ye", b"uye", b"eu", b"uu", b"ieu", b"uay", b"uoi", b"uou",
    b"uPi", b"uPu", b"Uoi", b"Uou", b"yeu",
];

/// Finals that may follow each group of vowel sequences.
const FINALS_AFTER_SEQUENCES: &[(&[&[u8]], u8)] = &[
    (&[b"a", b"e", b"oa"], ANY_FINAL),
    (
        &[
            b"A", b"B", b"o", b"O", b"u", b"ie", b"iE", b"uo", b"Uo", b"UP",
        ],
        ROUND,
    ),
    (&[b"E", b"i"], NO_NG),
    (&[b"P"], FINAL_M | FINAL_N | FINAL_P | FINAL_T),
    (&[b"U", b"uO", b"oB"], NO_P),
    (&[b"y"], FINAL_T),
    (&[b"oe"], FINAL_N | FINAL_T),
    (&[b"ua", b"uA"], FINAL_N | FINAL_NG | FINAL_T),
    (&[b"ue", b"uE"], FINAL_C | FINAL_CH | FINAL_N | FINAL_NH),
    (
        &[b"uy"],
        FINAL_C | FINAL_CH | FINAL_N | FINAL_NH | FINAL_P | FINAL_T,
    ),
    (&[b"ye"], FINAL_M | FINAL_N | FINAL_NG | FINAL_P | FINAL_T),
    (&[b"yE"], FINAL_M | FINAL_N | FINAL_NG | FINAL_T),
    (&[b"uye", b"uyE"], FINAL_N | FINAL_T),
];

const VOWEL_CODES: &[u8; 12] = b"aABeEioOPuUy";
/// Codes are ranked 1 to 12, so a sequence reads as a base 13 number and no
/// two sequences share a slot. The longest sequence has three vowels.
const SEQUENCE_SLOTS: usize = 13 * 13 * 13;
pub(crate) const COMPLETENESS_NONE: u8 = 0;
pub(crate) const COMPLETENESS_COMPLETE: u8 = 1;
pub(crate) const COMPLETENESS_INCOMPLETE: u8 = 2;

const K_ALLOWED_SEQUENCES: &[&[u8]] = &[
    b"e", b"i", b"y", b"E", b"eo", b"eu", b"Eu", b"ia", b"ie", b"iE", b"ieu", b"iEu",
];

const SLOT_E: usize = sequence_slot(b"e");
const SLOT_E_ROOF: usize = sequence_slot(b"E");
const SLOT_I: usize = sequence_slot(b"i");
const SLOT_Y: usize = sequence_slot(b"y");

const FLAG_K_ALLOWED: u8 = 1 << 2;
const COMPLETENESS_MASK: u8 = 0b11;

#[derive(Clone, Copy)]
pub(crate) struct VowelSlotInfo {
    flags: u8,
    pub allowed_finals: u8,
}

impl VowelSlotInfo {
    #[inline]
    pub fn completeness(self) -> u8 {
        self.flags & COMPLETENESS_MASK
    }

    #[inline]
    pub fn k_allowed(self) -> bool {
        self.flags & FLAG_K_ALLOWED != 0
    }
}

const fn code_rank(code: u8) -> usize {
    let mut index = 0;
    while index < VOWEL_CODES.len() {
        if VOWEL_CODES[index] == code {
            return index + 1;
        }
        index += 1;
    }
    0
}

const fn sequence_slot(sequence: &[u8]) -> usize {
    let mut slot = 0;
    let mut index = 0;
    while index < sequence.len() {
        slot = slot * 13 + code_rank(sequence[index]);
        index += 1;
    }
    slot
}

const fn vowel_slot_info_table() -> [VowelSlotInfo; SEQUENCE_SLOTS] {
    let mut table = [VowelSlotInfo {
        flags: COMPLETENESS_NONE,
        allowed_finals: 0,
    }; SEQUENCE_SLOTS];
    let mut index = 0;
    while index < COMPLETE_SEQUENCES.len() {
        table[sequence_slot(COMPLETE_SEQUENCES[index])].flags = COMPLETENESS_COMPLETE;
        index += 1;
    }
    index = 0;
    while index < INCOMPLETE_SEQUENCES.len() {
        table[sequence_slot(INCOMPLETE_SEQUENCES[index])].flags = COMPLETENESS_INCOMPLETE;
        index += 1;
    }
    index = 0;
    while index < K_ALLOWED_SEQUENCES.len() {
        table[sequence_slot(K_ALLOWED_SEQUENCES[index])].flags |= FLAG_K_ALLOWED;
        index += 1;
    }
    let mut group = 0;
    while group < FINALS_AFTER_SEQUENCES.len() {
        let (sequences, finals) = FINALS_AFTER_SEQUENCES[group];
        let mut seq_index = 0;
        while seq_index < sequences.len() {
            table[sequence_slot(sequences[seq_index])].allowed_finals = finals;
            seq_index += 1;
        }
        group += 1;
    }
    table
}

static VOWEL_SLOT_INFO: [VowelSlotInfo; SEQUENCE_SLOTS] = vowel_slot_info_table();

/// Single table lookup for vowel completeness, `k` compatibility, and allowed finals.
#[inline]
pub(crate) fn vowel_slot_info(slot: usize) -> VowelSlotInfo {
    VOWEL_SLOT_INFO[slot]
}

/// Compact classification of an initial consonant cluster for syllable validation rules.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum InitialKind {
    Other,
    Q,
    Qu,
    Gi,
    K,
    Hmt,
}

const FINAL_SINGLE_TABLE: [u8; 128] = final_single_table();

const fn final_single_table() -> [u8; 128] {
    let mut table = [0u8; 128];
    table[b'c' as usize] = FINAL_C;
    table[b'm' as usize] = FINAL_M;
    table[b'n' as usize] = FINAL_N;
    table[b'p' as usize] = FINAL_P;
    table[b't' as usize] = FINAL_T;
    table
}

/// Bit for a single-letter final consonant, 0 when invalid.
#[inline]
pub(crate) fn final_bit_single(byte: u8) -> u8 {
    let index = byte as usize;
    if index < FINAL_SINGLE_TABLE.len() {
        FINAL_SINGLE_TABLE[index]
    } else {
        0
    }
}

/// Bit for a two-letter final consonant cluster (`ch`, `ng`, `nh`), 0 when invalid.
#[inline]
pub(crate) fn final_bit_pair(first: u8, second: u8) -> u8 {
    match (first, second) {
        (b'c', b'h') => FINAL_CH,
        (b'n', b'g') => FINAL_NG,
        (b'n', b'h') => FINAL_NH,
        _ => 0,
    }
}

/// Classifies a valid two-letter initial consonant cluster; `None` when not a Vietnamese initial.
#[inline]
pub(crate) fn classify_initial_pair(first: u8, second: u8) -> Option<InitialKind> {
    match ((first as u16) << 8) | (second as u16) {
        0x6769 => Some(InitialKind::Gi), // "gi"
        0x7175 => Some(InitialKind::Qu), // "qu"
        0x6368 | 0x647a | 0x6768 | 0x6b68 | 0x6e67 | 0x6e68 | 0x7068 | 0x7468 | 0x7472 => {
            Some(InitialKind::Other)
        }
        _ => None,
    }
}

/// The initial/vowel pairs that never occur: no "gii", no "quu", and `k`
/// only before e, ê, i, y and the diphthongs that start with them.
#[inline]
pub(crate) fn initial_accepts_vowels(
    initial: InitialKind,
    first_vowel_index: usize,
    info: VowelSlotInfo,
) -> bool {
    match initial {
        InitialKind::Other | InitialKind::Hmt => true,
        InitialKind::Gi => first_vowel_index != 5,
        InitialKind::Qu => first_vowel_index != 9,
        InitialKind::Q => false,
        InitialKind::K => info.k_allowed(),
    }
}

/// "c" after i, ê or quy only starts ich, êch or quych: "dísc" and "mếc" are not words, so a
/// marked word that stops there is given back as typed ("disc", "pics"). Three words people
/// do write this way are kept: the interjection híc, míc (a microphone) and tíc (tíc tắc).
#[inline]
pub(crate) fn final_waits_for_h(initial: InitialKind, slot: usize, final_bit: u8) -> bool {
    if final_bit != FINAL_C {
        return false;
    }
    match slot {
        SLOT_I => initial != InitialKind::Hmt,
        SLOT_E_ROOF => true,
        SLOT_Y => initial == InitialKind::Qu,
        _ => false,
    }
}

/// Pairs that fail the vowel/final table but are still words: quynh, quỵch, giêng; quyc is the prefix of quych.
#[inline]
pub(crate) fn is_vowel_final_exception(initial: InitialKind, slot: usize, final_bit: u8) -> bool {
    match initial {
        InitialKind::Qu => {
            slot == SLOT_Y && final_bit & (FINAL_C | FINAL_CH | FINAL_N | FINAL_NH) != 0
        }
        InitialKind::Gi => {
            (slot == SLOT_E || slot == SLOT_E_ROOF) && final_bit & (FINAL_N | FINAL_NG) != 0
        }
        _ => false,
    }
}
