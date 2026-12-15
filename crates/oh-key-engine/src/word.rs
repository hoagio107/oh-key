//! The word being composed: letters plus one tone, with the syllable analysis
//! (initial, vowels, final), validity and tone placement derived from them.

use std::ops::{Deref, DerefMut};

use crate::letter::{CLASS_CONSONANT, CLASS_INVALID, Letter, MARK_BIT_HOOK, MARK_BIT_ROOF, Mark};
use crate::{MAX_WORD_LETTERS, ToneStyle, tables};

/// Fixed-capacity stack buffer for the letters of the word being composed.
/// Keeping `len` before `data` keeps the length and the first letters in one cache line.
pub(crate) struct LetterBuf {
    len: usize,
    data: [Letter; MAX_WORD_LETTERS],
}

impl Default for LetterBuf {
    fn default() -> Self {
        LetterBuf {
            len: 0,
            data: [Letter::new('\0', Mark::None, false); MAX_WORD_LETTERS],
        }
    }
}

impl LetterBuf {
    #[inline]
    pub fn clear(&mut self) {
        self.len = 0;
    }

    #[inline]
    pub fn push(&mut self, letter: Letter) {
        if self.len < MAX_WORD_LETTERS {
            self.data[self.len] = letter;
            self.len += 1;
        }
    }

    #[inline]
    pub fn pop(&mut self) -> Option<Letter> {
        if self.len == 0 {
            return None;
        }
        self.len -= 1;
        Some(self.data[self.len])
    }
}

impl Deref for LetterBuf {
    type Target = [Letter];

    #[inline]
    fn deref(&self) -> &[Letter] {
        &self.data[..self.len]
    }
}

impl DerefMut for LetterBuf {
    #[inline]
    fn deref_mut(&mut self) -> &mut [Letter] {
        &mut self.data[..self.len]
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Validity {
    Valid,
    /// A legal prefix that is not yet a word, such as "tie" waiting for its ê.
    Incomplete,
    Invalid,
}

/// Where the three parts of a syllable sit in the letters.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Layout {
    pub vowel_start: usize,
    pub vowel_end: usize,
}

impl Layout {
    #[inline]
    pub fn vowel_len(self) -> usize {
        self.vowel_end - self.vowel_start
    }
}

/// Longest vowel run any Vietnamese syllable has.
const LONGEST_VOWEL_RUN: usize = 3;

const PHASE_INITIAL: u8 = 0;
const PHASE_VOWEL: u8 = 1;
const PHASE_FINAL: u8 = 2;
const PHASE_INVALID: u8 = 3;

/// Incremental O(1) syllable state updated on every pushed letter, keeping validity and
/// vowel bounds ready without rescanning the word from index 0.
#[derive(Clone, Copy)]
struct SyllableState {
    phase: u8,
    initial: tables::InitialKind,
    initial_len: u8,
    vowel_slot: u16,
    vowel_len: u8,
    first_vowel: u8,
    final_len: u8,
    final_first: u8,
    validity: Validity,
}

impl Default for SyllableState {
    fn default() -> Self {
        SyllableState {
            phase: PHASE_INITIAL,
            initial: tables::InitialKind::Other,
            initial_len: 0,
            vowel_slot: 0,
            vowel_len: 0,
            first_vowel: 0,
            final_len: 0,
            final_first: 0,
            validity: Validity::Valid,
        }
    }
}

#[derive(Default)]
pub(crate) struct Word {
    pub tone: u8,
    /// Bitmask of vowel base letters (`a, e, i, o, u, y`) present in `letters`.
    pub vowel_bits: u8,
    /// Bitmask of non-`None` marks (`Roof`, `Hook`, `Stroke`) present in `letters`.
    pub mark_bits: u8,
    state: SyllableState,
    pub letters: LetterBuf,
}

impl Word {
    #[inline]
    pub fn clear(&mut self) {
        self.letters.clear();
        self.tone = 0;
        self.vowel_bits = 0;
        self.mark_bits = 0;
        self.state = SyllableState::default();
    }

    #[inline]
    pub fn push(&mut self, letter: Letter) {
        let index = self.letters.len();
        self.letters.push(letter);
        self.mark_bits |= letter.mark.bit();
        self.advance_state_and_vowel_bit(index, letter);
        #[cfg(debug_assertions)]
        debug_assert_eq!(self.state.validity, self.analyze_scan());
    }

    /// Appends a letter to an already-invalid (frozen) word without touching syllable state.
    #[inline]
    pub fn push_frozen(&mut self, letter: Letter) {
        self.letters.push(letter);
        self.vowel_bits |= letter.vowel_bit();
    }

    #[inline]
    pub fn pop(&mut self) -> Option<Letter> {
        let popped = self.letters.pop();
        if popped.is_some() {
            self.recompute_all();
        }
        popped
    }

    /// Sets `Mark::Stroke` on the initial `'d'` (`d` -> `đ`), which never changes syllable validity.
    #[inline]
    pub fn set_initial_stroke(&mut self) {
        self.letters[0].mark = Mark::Stroke;
        self.mark_bits |= crate::letter::MARK_BIT_STROKE;
        #[cfg(debug_assertions)]
        debug_assert_eq!(self.state.validity, self.analyze_scan());
    }

    #[inline]
    pub fn set_mark(&mut self, index: usize, mark: Mark) {
        let old = self.letters[index].mark;
        self.letters[index].mark = mark;
        if mark != Mark::None {
            self.mark_bits |= mark.bit();
            if old != Mark::None && old != mark {
                self.recompute_mark_bits();
            }
        } else if old != Mark::None {
            self.recompute_mark_bits();
        }
        // Fast path: changing a vowel's Roof/Hook mark in an existing valid/incomplete syllable
        // only updates the vowel slot (not the initial or final clusters).
        let vowel_start = usize::from(self.state.initial_len);
        let vowel_end = vowel_start + usize::from(self.state.vowel_len);
        if matches!(self.state.phase, PHASE_VOWEL | PHASE_FINAL)
            && index >= vowel_start
            && index < vowel_end
        {
            self.recompute_vowels_only();
        } else {
            self.recompute_state();
        }
    }

    #[inline]
    pub fn set_horn_pair(&mut self, first_index: usize) {
        self.letters[first_index].mark = Mark::Hook;
        self.letters[first_index + 1].mark = Mark::Hook;
        self.mark_bits |= MARK_BIT_HOOK;
        if matches!(self.state.phase, PHASE_VOWEL | PHASE_FINAL) {
            self.recompute_vowels_only();
        } else {
            self.recompute_state();
        }
    }

    fn recompute_vowels_only(&mut self) {
        let vowel_start = usize::from(self.state.initial_len);
        let vowel_end = vowel_start + usize::from(self.state.vowel_len);
        let letters = &*self.letters;
        let mut slot = 0usize;
        let mut first_vowel = 0usize;
        for (offset, &letter) in letters[vowel_start..vowel_end].iter().enumerate() {
            let class = letter.class();
            if class >= CLASS_CONSONANT {
                self.recompute_state();
                return;
            }
            if offset == 0 {
                first_vowel = usize::from(class);
            }
            slot = slot * 13 + usize::from(class) + 1;
        }
        let info = tables::vowel_slot_info(slot);
        let complete = match info.completeness() {
            tables::COMPLETENESS_COMPLETE => true,
            tables::COMPLETENESS_INCOMPLETE => false,
            _ => {
                self.state.phase = PHASE_INVALID;
                self.state.validity = Validity::Invalid;
                #[cfg(debug_assertions)]
                debug_assert_eq!(self.state.validity, self.analyze_scan());
                return;
            }
        };
        if !tables::initial_accepts_vowels(self.state.initial, first_vowel, info) {
            self.state.phase = PHASE_INVALID;
            self.state.validity = Validity::Invalid;
            #[cfg(debug_assertions)]
            debug_assert_eq!(self.state.validity, self.analyze_scan());
            return;
        }
        self.state.vowel_slot = slot as u16;
        self.state.first_vowel = first_vowel as u8;
        if self.state.phase == PHASE_VOWEL {
            self.state.validity = completeness(complete);
        } else {
            let final_bit = if self.state.final_len == 1 {
                tables::final_bit_single(self.state.final_first)
            } else {
                tables::final_bit_pair(
                    self.state.final_first,
                    letters[vowel_end + 1].cluster_code(),
                )
            };
            let allowed = info.allowed_finals & final_bit != 0;
            if final_bit == 0
                || (!allowed
                    && !tables::is_vowel_final_exception(self.state.initial, slot, final_bit))
                || (matches!(self.tone, 2..=4) && final_bit & tables::STOP_FINALS != 0)
            {
                self.state.phase = PHASE_INVALID;
                self.state.validity = Validity::Invalid;
            } else if tables::final_waits_for_h(self.state.initial, slot, final_bit) {
                self.state.validity = Validity::Incomplete;
            } else {
                self.state.validity = completeness(complete);
            }
        }
        #[cfg(debug_assertions)]
        debug_assert_eq!(self.state.validity, self.analyze_scan());
    }

    #[inline]
    pub fn restore_letter(&mut self, index: usize, letter: Letter) {
        self.letters[index] = letter;
        self.recompute_mark_bits();
        self.recompute_state();
    }

    #[inline]
    pub fn set_tone(&mut self, tone: u8) {
        self.tone = tone;
        if self.state.phase == PHASE_FINAL || self.state.phase == PHASE_INVALID {
            self.recompute_state();
        }
    }

    pub fn recompute_all(&mut self) {
        let mut vowels = 0u8;
        let mut marks = 0u8;
        for &letter in &*self.letters {
            vowels |= letter.vowel_bit();
            marks |= letter.mark.bit();
        }
        self.vowel_bits = vowels;
        self.mark_bits = marks;
        self.recompute_state();
    }

    #[inline]
    fn recompute_mark_bits(&mut self) {
        let mut marks = 0u8;
        for &letter in &*self.letters {
            marks |= letter.mark.bit();
        }
        self.mark_bits = marks;
    }

    fn recompute_state(&mut self) {
        self.state = SyllableState::default();
        let len = self.letters.len();
        for index in 0..len {
            let letter = self.letters[index];
            self.advance_state(index, letter);
            if self.state.phase == PHASE_INVALID {
                break;
            }
        }
        #[cfg(debug_assertions)]
        debug_assert_eq!(self.state.validity, self.analyze_scan());
    }

    #[inline]
    fn advance_state_and_vowel_bit(&mut self, index: usize, letter: Letter) {
        let class = letter.class();
        if class < CLASS_CONSONANT {
            self.vowel_bits |= crate::letter::vowel_bit_for_class(class);
        }
        if self.state.phase == PHASE_INVALID {
            return;
        }
        if class == CLASS_INVALID {
            self.state.phase = PHASE_INVALID;
            self.state.validity = Validity::Invalid;
            return;
        }
        match self.state.phase {
            PHASE_INITIAL => self.advance_initial(index, letter, class),
            PHASE_VOWEL => self.advance_vowel(index, letter, class),
            PHASE_FINAL => self.advance_final(letter, class),
            _ => {}
        }
    }

    #[inline]
    fn advance_state(&mut self, index: usize, letter: Letter) {
        if self.state.phase == PHASE_INVALID {
            return;
        }
        let class = letter.class();
        if class == CLASS_INVALID {
            self.state.phase = PHASE_INVALID;
            self.state.validity = Validity::Invalid;
            return;
        }
        match self.state.phase {
            PHASE_INITIAL => self.advance_initial(index, letter, class),
            PHASE_VOWEL => self.advance_vowel(index, letter, class),
            PHASE_FINAL => self.advance_final(letter, class),
            _ => {}
        }
    }

    #[inline]
    fn advance_initial(&mut self, index: usize, letter: Letter, class: u8) {
        if class == CLASS_CONSONANT {
            let byte = letter.cluster_code();
            match self.state.initial_len {
                0 => {
                    self.state.initial_len = 1;
                    self.state.initial = match byte {
                        b'q' => tables::InitialKind::Q,
                        b'k' => tables::InitialKind::K,
                        b'h' | b'm' | b't' => tables::InitialKind::Hmt,
                        _ => tables::InitialKind::Other,
                    };
                    self.state.validity = Validity::Valid;
                }
                1 => {
                    let b0 = self.letters[0].cluster_code();
                    match tables::classify_initial_pair(b0, byte) {
                        Some(kind) => {
                            self.state.initial_len = 2;
                            self.state.initial = kind;
                            self.state.validity = Validity::Valid;
                        }
                        None => {
                            self.state.phase = PHASE_INVALID;
                            self.state.validity = Validity::Invalid;
                        }
                    }
                }
                2 if self.letters[0].cluster_code() == b'n'
                    && self.letters[1].cluster_code() == b'g'
                    && byte == b'h' =>
                {
                    self.state.initial_len = 3;
                    self.state.initial = tables::InitialKind::Other;
                    self.state.validity = Validity::Valid;
                }
                _ => {
                    self.state.phase = PHASE_INVALID;
                    self.state.validity = Validity::Invalid;
                }
            }
            return;
        }
        // Special case: "qu" keeps its unmarked u in the initial cluster.
        if index == 1
            && self.letters[0].base == 'q'
            && letter.base == 'u'
            && letter.mark == Mark::None
        {
            self.state.initial_len = 2;
            self.state.initial = tables::InitialKind::Qu;
            self.state.validity = Validity::Valid;
            return;
        }
        // First vowel of the syllable.
        let slot = usize::from(class) + 1;
        let info = tables::vowel_slot_info(slot);
        let complete = match info.completeness() {
            tables::COMPLETENESS_COMPLETE => true,
            tables::COMPLETENESS_INCOMPLETE => false,
            _ => {
                self.state.phase = PHASE_INVALID;
                self.state.validity = Validity::Invalid;
                return;
            }
        };
        if !tables::initial_accepts_vowels(self.state.initial, usize::from(class), info) {
            self.state.phase = PHASE_INVALID;
            self.state.validity = Validity::Invalid;
            return;
        }
        self.state.phase = PHASE_VOWEL;
        self.state.vowel_slot = slot as u16;
        self.state.vowel_len = 1;
        self.state.first_vowel = class;
        self.state.validity = completeness(complete);
    }

    #[inline]
    fn advance_vowel(&mut self, index: usize, letter: Letter, class: u8) {
        if class < CLASS_CONSONANT {
            // Special case: "gi" + vowel moves the 'i' into the initial cluster.
            if index == 2
                && self.state.initial_len == 1
                && self.letters[0].base == 'g'
                && self.letters[1].base == 'i'
            {
                let slot = usize::from(class) + 1;
                let info = tables::vowel_slot_info(slot);
                let complete = match info.completeness() {
                    tables::COMPLETENESS_COMPLETE => true,
                    tables::COMPLETENESS_INCOMPLETE => false,
                    _ => {
                        self.state.phase = PHASE_INVALID;
                        self.state.validity = Validity::Invalid;
                        return;
                    }
                };
                if !tables::initial_accepts_vowels(
                    tables::InitialKind::Gi,
                    usize::from(class),
                    info,
                ) {
                    self.state.phase = PHASE_INVALID;
                    self.state.validity = Validity::Invalid;
                    return;
                }
                self.state.initial = tables::InitialKind::Gi;
                self.state.initial_len = 2;
                self.state.vowel_slot = slot as u16;
                self.state.vowel_len = 1;
                self.state.first_vowel = class;
                self.state.validity = completeness(complete);
                return;
            }
            if self.state.vowel_len == LONGEST_VOWEL_RUN as u8 {
                self.state.phase = PHASE_INVALID;
                self.state.validity = Validity::Invalid;
                return;
            }
            let slot = usize::from(self.state.vowel_slot) * 13 + usize::from(class) + 1;
            let info = tables::vowel_slot_info(slot);
            let complete = match info.completeness() {
                tables::COMPLETENESS_COMPLETE => true,
                tables::COMPLETENESS_INCOMPLETE => false,
                _ => {
                    self.state.phase = PHASE_INVALID;
                    self.state.validity = Validity::Invalid;
                    return;
                }
            };
            if !tables::initial_accepts_vowels(
                self.state.initial,
                usize::from(self.state.first_vowel),
                info,
            ) {
                self.state.phase = PHASE_INVALID;
                self.state.validity = Validity::Invalid;
                return;
            }
            self.state.vowel_slot = slot as u16;
            self.state.vowel_len += 1;
            self.state.validity = completeness(complete);
            return;
        }
        // First final consonant.
        let byte = letter.cluster_code();
        let final_bit = tables::final_bit_single(byte);
        let slot = usize::from(self.state.vowel_slot);
        let info = tables::vowel_slot_info(slot);
        let allowed = info.allowed_finals & final_bit != 0;
        if final_bit == 0
            || (!allowed && !tables::is_vowel_final_exception(self.state.initial, slot, final_bit))
        {
            self.state.phase = PHASE_INVALID;
            self.state.validity = Validity::Invalid;
            return;
        }
        if matches!(self.tone, 2..=4) && final_bit & tables::STOP_FINALS != 0 {
            self.state.phase = PHASE_INVALID;
            self.state.validity = Validity::Invalid;
            return;
        }
        self.state.phase = PHASE_FINAL;
        self.state.final_len = 1;
        self.state.final_first = byte;
        if tables::final_waits_for_h(self.state.initial, slot, final_bit) {
            self.state.validity = Validity::Incomplete;
        } else {
            self.state.validity =
                completeness(info.completeness() == tables::COMPLETENESS_COMPLETE);
        }
    }

    #[inline]
    fn advance_final(&mut self, letter: Letter, class: u8) {
        if class != CLASS_CONSONANT || self.state.final_len != 1 {
            self.state.phase = PHASE_INVALID;
            self.state.validity = Validity::Invalid;
            return;
        }
        let byte = letter.cluster_code();
        let final_bit = tables::final_bit_pair(self.state.final_first, byte);
        let slot = usize::from(self.state.vowel_slot);
        let info = tables::vowel_slot_info(slot);
        let allowed = info.allowed_finals & final_bit != 0;
        if final_bit == 0
            || (!allowed && !tables::is_vowel_final_exception(self.state.initial, slot, final_bit))
        {
            self.state.phase = PHASE_INVALID;
            self.state.validity = Validity::Invalid;
            return;
        }
        if matches!(self.tone, 2..=4) && final_bit & tables::STOP_FINALS != 0 {
            self.state.phase = PHASE_INVALID;
            self.state.validity = Validity::Invalid;
            return;
        }
        self.state.final_len = 2;
        self.state.validity = completeness(info.completeness() == tables::COMPLETENESS_COMPLETE);
    }

    #[inline]
    pub fn has_marks(&self) -> bool {
        self.tone != 0 || self.mark_bits != 0
    }

    /// True when a valid syllable with at least one vowel ends in a stop final (`c, ch, p, t`),
    /// which rejects tones 2..=4 (huyền, hỏi, ngã).
    #[inline]
    pub fn ends_with_stop_final(&self) -> bool {
        if self.state.phase != PHASE_FINAL {
            return false;
        }
        let letters = &*self.letters;
        let len = letters.len();
        match letters[len - 1].base {
            'c' | 'p' | 't' => true,
            'h' => len >= 2 && letters[len - 2].base == 'c',
            _ => false,
        }
    }

    /// The u of "qu" and the i of "gi" belong to the initial, not the vowels.
    /// The i of "gi" only counts as a consonant when a vowel follows it.
    #[inline]
    fn is_glide_consonant(&self, index: usize) -> bool {
        if index != 1 {
            return false;
        }
        let first = self.letters[0];
        let second = self.letters[1];
        if first.base == 'q' && second.base == 'u' && second.mark == Mark::None {
            return true;
        }
        let vowel_follows = self.letters.get(2).is_some_and(|letter| letter.is_vowel());
        first.base == 'g' && second.base == 'i' && vowel_follows
    }

    #[inline]
    pub fn layout(&self) -> Layout {
        if self.state.phase != PHASE_INVALID {
            let vowel_start = usize::from(self.state.initial_len);
            let vowel_end = vowel_start + usize::from(self.state.vowel_len);
            let layout = Layout {
                vowel_start,
                vowel_end,
            };
            debug_assert_eq!(layout.vowel_start, self.layout_scan().vowel_start);
            debug_assert_eq!(layout.vowel_end, self.layout_scan().vowel_end);
            return layout;
        }
        self.layout_scan()
    }

    fn layout_scan(&self) -> Layout {
        let letters = &*self.letters;
        let letter_count = letters.len();
        let mut vowel_start = 0;
        while vowel_start < letter_count {
            let letter = letters[vowel_start];
            if letter.is_vowel() && !self.is_glide_consonant(vowel_start) {
                break;
            }
            vowel_start += 1;
        }
        let mut vowel_end = vowel_start;
        while vowel_end < letter_count && letters[vowel_end].is_vowel() {
            vowel_end += 1;
        }
        Layout {
            vowel_start,
            vowel_end,
        }
    }

    #[inline]
    pub fn has_vowels(&self) -> bool {
        if self.state.phase != PHASE_INVALID {
            return self.state.vowel_len > 0;
        }
        self.vowel_bits != 0 && self.layout_scan().vowel_len() > 0
    }

    /// Returns the incrementally maintained syllable validity in O(1).
    #[inline]
    pub fn analyze(&self) -> Validity {
        #[cfg(debug_assertions)]
        debug_assert_eq!(self.state.validity, self.analyze_scan());
        self.state.validity
    }

    /// Full reference scan, kept in debug builds to verify the incremental automaton.
    #[cfg(debug_assertions)]
    fn analyze_scan(&self) -> Validity {
        let letters = &*self.letters;
        let len = letters.len();
        if len == 0 {
            return Validity::Valid;
        }
        let mut index = 0;
        let mut initial = [0u8; 3];
        let mut initial_len = 0;
        while index < len {
            let letter = letters[index];
            let class = letter.class();
            if class == CLASS_INVALID {
                return Validity::Invalid;
            }
            if class < CLASS_CONSONANT && !self.is_glide_consonant(index) {
                break;
            }
            if initial_len == 3 {
                return Validity::Invalid;
            }
            initial[initial_len] = letter.cluster_code();
            initial_len += 1;
            index += 1;
        }
        let initial = match initial_len {
            0 => tables::InitialKind::Other,
            1 => match initial[0] {
                b'q' => tables::InitialKind::Q,
                b'k' => tables::InitialKind::K,
                b'h' | b'm' | b't' => tables::InitialKind::Hmt,
                _ => tables::InitialKind::Other,
            },
            2 => match tables::classify_initial_pair(initial[0], initial[1]) {
                Some(kind) => kind,
                None => return Validity::Invalid,
            },
            3 if initial == *b"ngh" => tables::InitialKind::Other,
            _ => return Validity::Invalid,
        };
        if index == len {
            return Validity::Valid;
        }
        let mut slot = 0usize;
        let mut vowel_len = 0usize;
        let mut first_vowel_index = 0usize;
        while index < len {
            let class = letters[index].class();
            if class == CLASS_INVALID {
                return Validity::Invalid;
            }
            if class == CLASS_CONSONANT {
                break;
            }
            if vowel_len == LONGEST_VOWEL_RUN {
                return Validity::Invalid;
            }
            if vowel_len == 0 {
                first_vowel_index = usize::from(class);
            }
            slot = slot * 13 + usize::from(class) + 1;
            vowel_len += 1;
            index += 1;
        }
        let info = tables::vowel_slot_info(slot);
        let complete = match info.completeness() {
            tables::COMPLETENESS_COMPLETE => true,
            tables::COMPLETENESS_INCOMPLETE => false,
            _ => return Validity::Invalid,
        };
        if !tables::initial_accepts_vowels(initial, first_vowel_index, info) {
            return Validity::Invalid;
        }
        let final_bit = match len - index {
            0 => return completeness(complete),
            1 => {
                let last = letters[index];
                if last.class() != CLASS_CONSONANT {
                    return Validity::Invalid;
                }
                tables::final_bit_single(last.cluster_code())
            }
            2 => {
                let first = letters[index];
                let second = letters[index + 1];
                if first.class() != CLASS_CONSONANT || second.class() != CLASS_CONSONANT {
                    return Validity::Invalid;
                }
                tables::final_bit_pair(first.cluster_code(), second.cluster_code())
            }
            _ => return Validity::Invalid,
        };
        let allowed = info.allowed_finals & final_bit != 0;
        if final_bit == 0
            || (!allowed && !tables::is_vowel_final_exception(initial, slot, final_bit))
        {
            return Validity::Invalid;
        }
        let refused_tone = matches!(self.tone, 2..=4);
        if refused_tone && final_bit & tables::STOP_FINALS != 0 {
            return Validity::Invalid;
        }
        if tables::final_waits_for_h(initial, slot, final_bit) {
            return Validity::Incomplete;
        }
        completeness(complete)
    }

    /// Index of the letter that carries the tone, `None` when there is no tone
    /// or no vowel.
    pub fn tone_position(&self, style: ToneStyle) -> Option<usize> {
        if self.tone == 0 {
            return None;
        }
        let layout = self.layout();
        if layout.vowel_len() == 0 {
            return None;
        }
        let vowels = &self.letters[layout.vowel_start..layout.vowel_end];
        let offset = if vowels.len() == 1 {
            0
        } else {
            self.tone_offset_in(vowels, layout, style)
        };
        Some(layout.vowel_start + offset)
    }

    fn tone_offset_in(&self, vowels: &[Letter], layout: Layout, style: ToneStyle) -> usize {
        if self.mark_bits & MARK_BIT_ROOF != 0
            && let Some(roofed) = vowels.iter().position(|letter| letter.mark == Mark::Roof)
        {
            return roofed;
        }
        if self.mark_bits & MARK_BIT_HOOK != 0
            && let Some(hooked) = vowels.iter().position(|letter| letter.mark == Mark::Hook)
        {
            // In ươ the tone goes on the ơ.
            let horned_o = vowels
                .iter()
                .position(|letter| letter.base == 'o' && letter.mark == Mark::Hook);
            return horned_o.unwrap_or(hooked);
        }
        if vowels.len() == 3 {
            return 1;
        }
        let has_final = layout.vowel_end < self.letters.len();
        let pair = (vowels[0].base, vowels[1].base);
        let modern_second =
            style == ToneStyle::Modern && matches!(pair, ('o', 'a') | ('o', 'e') | ('u', 'y'));
        usize::from(modern_second || has_final)
    }

    /// Writes the word as NFC text using pre-encoded UTF-8 tables.
    pub fn render(&self, style: ToneStyle, output: &mut String) {
        let letters = &*self.letters;
        if self.tone == 0 {
            for &letter in letters {
                letter.push_utf8(0, output);
            }
            return;
        }
        let Some(pos) = self.tone_position(style) else {
            for &letter in letters {
                letter.push_utf8(0, output);
            }
            return;
        };
        for &letter in &letters[..pos] {
            letter.push_utf8(0, output);
        }
        letters[pos].push_utf8(self.tone, output);
        for &letter in &letters[pos + 1..] {
            letter.push_utf8(0, output);
        }
    }
}

#[inline]
fn completeness(complete: bool) -> Validity {
    if complete {
        Validity::Valid
    } else {
        Validity::Incomplete
    }
}
