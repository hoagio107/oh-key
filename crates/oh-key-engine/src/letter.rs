//! One letter of the word being composed: a base letter, a mark and a case.
//! The tone is not stored here: a Vietnamese word carries one tone, kept on the word.

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Mark {
    None,
    /// Circumflex: â ê ô.
    Roof,
    /// Horn or breve: ă ơ ư.
    Hook,
    /// Crossbar: đ.
    Stroke,
}

pub(crate) const MARK_BIT_ROOF: u8 = 1 << 0;
pub(crate) const MARK_BIT_HOOK: u8 = 1 << 1;
pub(crate) const MARK_BIT_STROKE: u8 = 1 << 2;

pub(crate) const VOWEL_BIT_A: u8 = 1 << 0;
pub(crate) const VOWEL_BIT_E: u8 = 1 << 1;
pub(crate) const VOWEL_BIT_I: u8 = 1 << 2;
pub(crate) const VOWEL_BIT_O: u8 = 1 << 3;
pub(crate) const VOWEL_BIT_U: u8 = 1 << 4;
pub(crate) const VOWEL_BIT_Y: u8 = 1 << 5;

impl Mark {
    #[inline]
    pub const fn bit(self) -> u8 {
        match self {
            Mark::None => 0,
            Mark::Roof => MARK_BIT_ROOF,
            Mark::Hook => MARK_BIT_HOOK,
            Mark::Stroke => MARK_BIT_STROKE,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Letter {
    /// Lowercase base letter without any mark.
    pub base: char,
    pub mark: Mark,
    pub upper: bool,
}

/// Index of every Vietnamese vowel: a â ă e ê i o ô ơ u ư y.
const VOWEL_TONED_CHARS: [[char; 6]; 12] = [
    ['a', 'á', 'à', 'ả', 'ã', 'ạ'],
    ['â', 'ấ', 'ầ', 'ẩ', 'ẫ', 'ậ'],
    ['ă', 'ắ', 'ằ', 'ẳ', 'ẵ', 'ặ'],
    ['e', 'é', 'è', 'ẻ', 'ẽ', 'ẹ'],
    ['ê', 'ế', 'ề', 'ể', 'ễ', 'ệ'],
    ['i', 'í', 'ì', 'ỉ', 'ĩ', 'ị'],
    ['o', 'ó', 'ò', 'ỏ', 'õ', 'ọ'],
    ['ô', 'ố', 'ồ', 'ổ', 'ỗ', 'ộ'],
    ['ơ', 'ớ', 'ờ', 'ở', 'ỡ', 'ợ'],
    ['u', 'ú', 'ù', 'ủ', 'ũ', 'ụ'],
    ['ư', 'ứ', 'ừ', 'ử', 'ữ', 'ự'],
    ['y', 'ý', 'ỳ', 'ỷ', 'ỹ', 'ỵ'],
];

/// Pre-encoded UTF-8 strings for every Vietnamese vowel and tone:
/// indices `0..12` are lowercase, `12..24` are uppercase.
const VOWEL_UTF8: [[&str; 6]; 24] = [
    ["a", "á", "à", "ả", "ã", "ạ"],
    ["â", "ấ", "ầ", "ẩ", "ẫ", "ậ"],
    ["ă", "ắ", "ằ", "ẳ", "ẵ", "ặ"],
    ["e", "é", "è", "ẻ", "ẽ", "ẹ"],
    ["ê", "ế", "ề", "ể", "ễ", "ệ"],
    ["i", "í", "ì", "ỉ", "ĩ", "ị"],
    ["o", "ó", "ò", "ỏ", "õ", "ọ"],
    ["ô", "ố", "ồ", "ổ", "ỗ", "ộ"],
    ["ơ", "ớ", "ờ", "ở", "ỡ", "ợ"],
    ["u", "ú", "ù", "ủ", "ũ", "ụ"],
    ["ư", "ứ", "ừ", "ử", "ữ", "ự"],
    ["y", "ý", "ỳ", "ỷ", "ỹ", "ỵ"],
    ["A", "Á", "À", "Ả", "Ã", "Ạ"],
    ["Â", "Ấ", "Ầ", "Ẩ", "Ẫ", "Ậ"],
    ["Ă", "Ắ", "Ằ", "Ẳ", "Ẵ", "Ặ"],
    ["E", "É", "È", "Ẻ", "Ẽ", "Ẹ"],
    ["Ê", "Ế", "Ề", "Ể", "Ễ", "Ệ"],
    ["I", "Í", "Ì", "Ỉ", "Ĩ", "Ị"],
    ["O", "Ó", "Ò", "Ỏ", "Õ", "Ọ"],
    ["Ô", "Ố", "Ồ", "Ổ", "Ỗ", "Ộ"],
    ["Ơ", "Ớ", "Ờ", "Ở", "Ỡ", "Ợ"],
    ["U", "Ú", "Ù", "Ủ", "Ũ", "Ụ"],
    ["Ư", "Ứ", "Ừ", "Ử", "Ữ", "Ự"],
    ["Y", "Ý", "Ỳ", "Ỷ", "Ỹ", "Ỵ"],
];

/// Base letter and mark for each vowel index, the inverse of `VOWEL_INDEX_BY_BASE`.
const VOWEL_BASE_AND_MARK: [(char, Mark); 12] = [
    ('a', Mark::None),
    ('a', Mark::Roof),
    ('a', Mark::Hook),
    ('e', Mark::None),
    ('e', Mark::Roof),
    ('i', Mark::None),
    ('o', Mark::None),
    ('o', Mark::Roof),
    ('o', Mark::Hook),
    ('u', Mark::None),
    ('u', Mark::Hook),
    ('y', Mark::None),
];

pub(crate) const NOT_A_VOWEL: u8 = u8::MAX;
pub(crate) const CLASS_CONSONANT: u8 = 12;
pub(crate) const CLASS_INVALID: u8 = u8::MAX;

/// Vowel bitmask indexed by vowel class `0..12` (a, â, ă, e, ê, i, o, ô, ơ, u, ư, y).
const VOWEL_BIT_BY_CLASS: [u8; 12] = [
    VOWEL_BIT_A,
    VOWEL_BIT_A,
    VOWEL_BIT_A,
    VOWEL_BIT_E,
    VOWEL_BIT_E,
    VOWEL_BIT_I,
    VOWEL_BIT_O,
    VOWEL_BIT_O,
    VOWEL_BIT_O,
    VOWEL_BIT_U,
    VOWEL_BIT_U,
    VOWEL_BIT_Y,
];

#[inline]
pub(crate) fn vowel_bit_for_class(class: u8) -> u8 {
    VOWEL_BIT_BY_CLASS[usize::from(class)]
}

/// Vowel bitmask for each ASCII base letter (`a, e, i, o, u, y`), zero for others.
const VOWEL_BIT_BY_BASE: [u8; 128] = vowel_bit_table();

const fn vowel_bit_table() -> [u8; 128] {
    let mut table = [0u8; 128];
    table[b'a' as usize] = VOWEL_BIT_A;
    table[b'e' as usize] = VOWEL_BIT_E;
    table[b'i' as usize] = VOWEL_BIT_I;
    table[b'o' as usize] = VOWEL_BIT_O;
    table[b'u' as usize] = VOWEL_BIT_U;
    table[b'y' as usize] = VOWEL_BIT_Y;
    table
}

/// Vowel index for each ASCII base letter and mark (None, Roof, Hook, Stroke),
/// so asking whether a letter is a vowel is one array read.
const VOWEL_INDEX_BY_BASE: [[u8; 4]; 128] = vowel_index_table();

/// Single-lookup Vietnamese letter class for ASCII base + mark:
/// 0..=11 = vowel index, 12 = Vietnamese consonant, 255 = not Vietnamese.
const LETTER_CLASS_BY_BASE: [[u8; 4]; 128] = letter_class_table();

const fn vowel_index_table() -> [[u8; 4]; 128] {
    let mut table = [[NOT_A_VOWEL; 4]; 128];
    table[b'a' as usize] = [0, 1, 2, NOT_A_VOWEL];
    table[b'e' as usize] = [3, 4, NOT_A_VOWEL, NOT_A_VOWEL];
    table[b'i' as usize][0] = 5;
    table[b'o' as usize] = [6, 7, 8, NOT_A_VOWEL];
    table[b'u' as usize][0] = 9;
    table[b'u' as usize][2] = 10;
    table[b'y' as usize][0] = 11;
    table
}

const fn letter_class_table() -> [[u8; 4]; 128] {
    let vowels = vowel_index_table();
    let mut table = [[CLASS_INVALID; 4]; 128];
    let mut byte = 0;
    while byte < 128 {
        let mut mark = 0;
        while mark < 4 {
            if vowels[byte][mark] != NOT_A_VOWEL {
                table[byte][mark] = vowels[byte][mark];
            }
            mark += 1;
        }
        byte += 1;
    }
    table[b'd' as usize][0] = CLASS_CONSONANT;
    table[b'd' as usize][3] = CLASS_CONSONANT;
    let consonants = b"bcghklmnpqrstvxz";
    let mut index = 0;
    while index < consonants.len() {
        table[consonants[index] as usize][0] = CLASS_CONSONANT;
        index += 1;
    }
    table
}

impl Letter {
    pub fn new(base: char, mark: Mark, upper: bool) -> Letter {
        Letter { base, mark, upper }
    }

    /// A letter exactly as typed, without any mark.
    pub fn plain(key: char) -> Letter {
        if key.is_ascii() {
            return Letter::new(
                key.to_ascii_lowercase(),
                Mark::None,
                key.is_ascii_uppercase(),
            );
        }
        let mut lowercase = key.to_lowercase();
        let base = lowercase.next().unwrap_or(key);
        let case_survives_round_trip =
            lowercase.next().is_none() && base.to_uppercase().eq(key.to_uppercase());
        if key.is_uppercase() && case_survives_round_trip {
            return Letter::new(base, Mark::None, true);
        }
        // Lowercase letters, and letters like İ and ǅ that do not lowercase and
        // capitalize back to themselves, are kept exactly as typed.
        Letter::new(key, Mark::None, false)
    }

    /// The letter and tone a Vietnamese character such as 'ệ' or 'Đ' is made of; `None` for
    /// any other character.
    pub fn from_vietnamese_char(character: char) -> Option<(Letter, u8)> {
        let upper = character.is_uppercase();
        let lower = character.to_lowercase().next()?;
        if lower == 'đ' {
            return Some((Letter::new('d', Mark::Stroke, upper), 0));
        }
        for (vowel_index, toned_chars) in VOWEL_TONED_CHARS.iter().enumerate() {
            if let Some(tone) = toned_chars.iter().position(|&toned| toned == lower) {
                let (base, mark) = VOWEL_BASE_AND_MARK[vowel_index];
                return Some((Letter::new(base, mark, upper), tone as u8));
            }
        }
        None
    }

    #[inline]
    pub fn vowel_bit(self) -> u8 {
        let base = self.base as usize;
        if base < VOWEL_BIT_BY_BASE.len() {
            VOWEL_BIT_BY_BASE[base]
        } else {
            0
        }
    }

    /// 0..=11 for Vietnamese vowels, `CLASS_CONSONANT` (12) for Vietnamese consonants,
    /// `CLASS_INVALID` (255) for everything else.
    #[inline]
    pub fn class(self) -> u8 {
        let base = self.base as usize;
        if base >= LETTER_CLASS_BY_BASE.len() {
            return CLASS_INVALID;
        }
        LETTER_CLASS_BY_BASE[base][self.mark as usize]
    }

    #[inline]
    pub fn vowel_index(self) -> Option<usize> {
        let base = self.base as usize;
        if base >= VOWEL_INDEX_BY_BASE.len() {
            return None;
        }
        match VOWEL_INDEX_BY_BASE[base][self.mark as usize] {
            NOT_A_VOWEL => None,
            index => Some(usize::from(index)),
        }
    }

    #[inline]
    pub fn is_vowel(self) -> bool {
        self.vowel_index().is_some()
    }

    /// Byte used when looking up consonant clusters; the stroked d is `D`.
    #[inline]
    pub fn cluster_code(self) -> u8 {
        if self.base == 'd' && self.mark == Mark::Stroke {
            b'D'
        } else {
            self.base as u8
        }
    }

    /// Appends the NFC UTF-8 representation of this letter carrying `tone` (0 = no tone)
    /// directly to `output`, avoiding runtime UTF-32-to-UTF-8 encoding on Vietnamese vowels.
    #[inline]
    pub fn push_utf8(self, tone: u8, output: &mut String) {
        if let Some(index) = self.vowel_index() {
            let row = if self.upper { index + 12 } else { index };
            output.push_str(VOWEL_UTF8[row][usize::from(tone)]);
            return;
        }
        if self.base == 'd' && self.mark == Mark::Stroke {
            output.push_str(if self.upper { "Đ" } else { "đ" });
            return;
        }
        if !self.upper {
            output.push(self.base);
            return;
        }
        if self.base.is_ascii() {
            output.push(self.base.to_ascii_uppercase());
        } else {
            output.push(self.base.to_uppercase().next().unwrap_or(self.base));
        }
    }
}
