//! oh-key typing engine: turns keystrokes into Vietnamese text.
//!
//! The engine keeps the word being composed as letters plus one tone and
//! derives the displayed text from them after every key, so a tone can follow
//! its vowel in any order and moves by itself when the vowels change. The
//! engine never touches the operating system: a frontend feeds keys in and
//! shows `preedit()` or the committed text.

#![forbid(unsafe_code)]

mod english;
mod letter;
mod method;
mod tables;
mod undo_idioms;
mod word;

use letter::{
    Letter, MARK_BIT_HOOK, MARK_BIT_ROOF, MARK_BIT_STROKE, Mark, VOWEL_BIT_A, VOWEL_BIT_E,
    VOWEL_BIT_O, VOWEL_BIT_U,
};
use method::{Action, HookKind, action_for};
use word::{Validity, Word};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum InputMethod {
    Telex,
    Vni,
    Viqr,
    /// Telex without the `w` shortcut for ư and without the bracket keys.
    SimpleTelex,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ToneStyle {
    /// The tone goes on the second vowel of oa, oe, uy: "hoà", "thuý".
    Modern,
    /// The tone goes on the first vowel of an open syllable: "hòa", "thúy".
    Classic,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Config {
    pub input_method: InputMethod,
    pub tone_style: ToneStyle,
    /// Marks may be typed after the letters they belong to ("hoaf", "dod" -> "đo").
    pub free_tone_placement: bool,
    pub spell_check: bool,
    /// Give back the typed keys when the word is not Vietnamese ("text").
    pub restore_invalid_word: bool,
    pub macro_enabled: bool,
}

impl Default for Config {
    fn default() -> Self {
        Config {
            input_method: InputMethod::Telex,
            tone_style: ToneStyle::Modern,
            free_tone_placement: true,
            spell_check: true,
            restore_invalid_word: true,
            macro_enabled: false,
        }
    }
}

#[derive(Clone, PartialEq, Eq, Debug)]
pub enum KeyResult {
    /// The composing word changed; show `preedit()`.
    Composing,
    /// A word boundary was reached: commit this text, boundary included.
    Commit(String),
    /// The engine did not use the key and nothing is composing.
    PassThrough,
}

/// Borrowed counterpart of `KeyResult` that reuses the engine's internal commit buffer
/// so hot callers (keyboard hooks, input methods, benchmarks) allocate nothing per word.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum KeyResultRef<'a> {
    /// The composing word changed; show `preedit()`.
    Composing,
    /// A word boundary was reached: commit this text, boundary included.
    Commit(&'a str),
    /// The engine did not use the key and nothing is composing.
    PassThrough,
}

/// A word never grows past this; a longer run is committed as it is.
pub(crate) const MAX_WORD_LETTERS: usize = 48;
const LONGEST_ENGLISH_WORD: usize = 24;
/// Bytes kept free after a committed word for the key that ended it.
const BOUNDARY_ROOM: usize = 4;
/// Sentinel for `tone_undo_key_index` when no tone-undo key is tracked.
const NO_TONE_UNDO: u8 = u8::MAX;

/// Fast-guard bitmask checked once at the entry of `process_key_ref`.
const GUARD_FROZEN: u8 = 1 << 0;
const GUARD_ESCAPE: u8 = 1 << 1;
const GUARD_REPLAY: u8 = 1 << 2;
const GUARD_MAPPED: u8 = 1 << 3;
const GUARD_APOSTROPHE: u8 = 1 << 4;
const GUARD_RESUMED_LITERAL: u8 = 1 << 5;

const CODE_PREFIX_NONE: u8 = 0;
const CODE_PREFIX_HASH: u8 = 1;
const CODE_PREFIX_DIGIT_AFTER_PREFIX: u8 = 2;
const CODE_PREFIX_LEADING_ZERO: u8 = 3;

/// ASCII fast path for `char::is_alphabetic` so Latin keys avoid Unicode table lookups.
#[inline]
fn is_letter(key: char) -> bool {
    if key.is_ascii() {
        key.is_ascii_alphabetic()
    } else {
        key.is_alphabetic()
    }
}
/// Backspacing over more boundary keys than this ("word.!?…") no longer reaches the word.
const MAX_BOUNDARIES_AFTER_WORD: u8 = 8;

/// Copy of up to `MAX_WORD_LETTERS` keys on the stack, so the word can be rebuilt from them
/// without allocating.
fn copy_keys(keys: &[char]) -> ([char; MAX_WORD_LETTERS], usize) {
    let mut copy = ['\0'; MAX_WORD_LETTERS];
    let count = keys.len().min(MAX_WORD_LETTERS);
    copy[..count].copy_from_slice(&keys[..count]);
    (copy, count)
}

/// Asks an English word rule about these letters, in any case. Works on the stack: this runs
/// when a word ends.
fn english_rule_holds(letters: impl Iterator<Item = char>, rule: fn(&[u8]) -> bool) -> bool {
    let mut lowercase = [0u8; LONGEST_ENGLISH_WORD];
    let mut count = 0;
    for letter in letters {
        if count == LONGEST_ENGLISH_WORD || !letter.is_ascii_alphabetic() {
            return false;
        }
        lowercase[count] = letter.to_ascii_lowercase() as u8;
        count += 1;
    }
    rule(&lowercase[..count])
}

pub struct Engine {
    config: Config,
    /// Bitmask of `GUARD_*` flags: zero on the common path so one test skips frozen/escape/replay/mapped.
    fast_guard: u8,
    /// Some key already changed the word, so restoring it can matter.
    transformed: bool,
    /// A mark key was pressed twice and its second press typed the letter.
    key_undone: bool,
    /// Index in `raw_keys` of a tone key pressed twice to type its letter ("miss"), or `NO_TONE_UNDO`.
    tone_undo_key_index: u8,
    /// A mark was undone by a key typed apart from the one that set it ("posts", "seemed").
    undo_apart: bool,
    /// The last word boundary was a symbol or digit, not a space: `a[0]`, `){`, `#ff`.
    after_symbol: bool,
    /// Tracks `#`, `#<digits>`, `<word><digits>`, and leading `0` so hex literals stay raw.
    code_prefix: u8,
    /// Unclosed literal `[` on the current line, capped at 16.
    open_square_brackets: u8,
    /// Unclosed literal `{` on the current line, capped at 16.
    open_curly_braces: u8,
    /// Last literal boundary or bracket committed or passed through, for `<BS>` tracking.
    last_pass_char: char,
    /// An escape key was used in the word, so its raw keys no longer replay to what is shown.
    escaped: bool,
    /// Boundary keys typed since the previous word; 0 when there is no word to pick up.
    boundaries_after_previous_word: u8,
    /// A backspace took off the letter a third press of a mark key had put back, or picked a
    /// finished word back up: a word that ends before another key is given as it is shown.
    ends_as_shown: bool,
    /// Key that produced a fixed letter on the previous press (ww, ]]).
    last_mapped_key: Option<char>,
    word: Word,
    /// Every key typed into the current word, used to restore it.
    raw_keys: Vec<char>,
    preedit: String,
    /// The last word finished by a boundary key, kept so that backspacing over the boundary
    /// picks it back up: its keys, its byte length inside `committed` (without the boundary),
    /// and `after_symbol` at its start.
    previous_word_keys: Vec<char>,
    committed: String,
    previous_word_len: usize,
    previous_word_after_symbol: bool,
    macros: Vec<(String, String)>,
    /// A second engine that types keys on the side, to see what they would show.
    trial: Option<Box<Engine>>,
}

impl Default for Engine {
    fn default() -> Self {
        Engine::new(Config::default())
    }
}

impl Engine {
    pub fn new(config: Config) -> Self {
        Engine {
            config,
            fast_guard: 0,
            transformed: false,
            key_undone: false,
            tone_undo_key_index: NO_TONE_UNDO,
            undo_apart: false,
            after_symbol: false,
            code_prefix: CODE_PREFIX_NONE,
            open_square_brackets: 0,
            open_curly_braces: 0,
            last_pass_char: '\0',
            escaped: false,
            boundaries_after_previous_word: 0,
            ends_as_shown: false,
            last_mapped_key: None,
            word: Word::default(),
            raw_keys: Vec::with_capacity(MAX_WORD_LETTERS),
            preedit: String::with_capacity(MAX_WORD_LETTERS * 3 + BOUNDARY_ROOM),
            previous_word_keys: Vec::with_capacity(MAX_WORD_LETTERS),
            committed: String::with_capacity(MAX_WORD_LETTERS * 3 + BOUNDARY_ROOM),
            previous_word_len: 0,
            previous_word_after_symbol: false,
            macros: Vec::new(),
            trial: None,
        }
    }

    #[inline]
    fn set_guard(&mut self, bit: u8, on: bool) {
        if on {
            self.fast_guard |= bit;
        } else {
            self.fast_guard &= !bit;
        }
    }

    #[inline]
    fn is_frozen(&self) -> bool {
        self.fast_guard & GUARD_FROZEN != 0
    }

    pub fn set_config(&mut self, config: Config) {
        self.config = config;
        self.refresh_preedit();
    }

    pub fn preedit(&self) -> &str {
        &self.preedit
    }

    pub fn is_composing(&self) -> bool {
        !self.word.letters.is_empty()
    }

    #[inline]
    pub fn reset(&mut self) {
        self.word.clear();
        self.raw_keys.clear();
        self.preedit.clear();
        self.fast_guard = 0;
        self.transformed = false;
        self.key_undone = false;
        self.tone_undo_key_index = NO_TONE_UNDO;
        self.undo_apart = false;
        self.last_mapped_key = None;
        self.after_symbol = false;
        self.code_prefix = CODE_PREFIX_NONE;
        self.open_square_brackets = 0;
        self.open_curly_braces = 0;
        self.last_pass_char = '\0';
        self.escaped = false;
        self.boundaries_after_previous_word = 0;
        self.ends_as_shown = false;
    }

    /// Returns the composing word and clears it.
    pub fn commit(&mut self) -> String {
        self.commit_ref().to_owned()
    }

    /// Borrowed zero-allocation counterpart of `commit`.
    pub fn commit_ref(&mut self) -> &str {
        if !self.is_composing() {
            self.reset();
            return "";
        }
        if self.fast_guard & GUARD_APOSTROPHE != 0 {
            self.fast_guard &= !GUARD_APOSTROPHE;
            self.preedit.pop();
            self.build_committed_word(false, false);
            self.committed.push('\'');
            return &self.committed;
        }
        self.build_committed_word(false, false);
        &self.committed
    }

    /// Adds a text shortcut, used when `macro_enabled` and the word ends.
    pub fn add_macro(&mut self, shortcut: &str, replacement: &str) {
        self.macros
            .push((shortcut.to_lowercase(), replacement.to_owned()));
    }

    pub fn clear_macros(&mut self) {
        self.macros.clear();
    }

    /// Deletes the last letter of the composing word. With no word composing the host deletes
    /// the character itself (`PassThrough`); when that character was the last boundary after a
    /// finished word, the word is picked back up and `is_composing()` turns true, with
    /// `preedit()` equal to the word's text now before the cursor.
    pub fn backspace(&mut self) -> KeyResult {
        if self.fast_guard & GUARD_APOSTROPHE != 0 {
            self.fast_guard &= !GUARD_APOSTROPHE;
            self.preedit.pop();
            return KeyResult::Composing;
        }
        let Some(last_index) = self.word.letters.len().checked_sub(1) else {
            match self.last_pass_char {
                '[' => {
                    self.open_square_brackets = self.open_square_brackets.saturating_sub(1);
                    self.after_symbol = false;
                }
                '{' => {
                    self.open_curly_braces = self.open_curly_braces.saturating_sub(1);
                    self.after_symbol = false;
                }
                _ => {}
            }
            self.last_pass_char = '\0';
            self.step_back_toward_previous_word();
            self.ends_as_shown = self.is_composing();
            return KeyResult::PassThrough;
        };
        let was_resumed_literal = self.fast_guard & GUARD_RESUMED_LITERAL != 0;
        let shows_all_typed_keys = self.preedit.chars().eq(self.raw_keys.iter().copied());
        let shows_typed_keys = (self.fast_guard & (GUARD_FROZEN | GUARD_REPLAY) != 0)
            && !self.escaped
            && shows_all_typed_keys;
        let keys_can_be_typed_again =
            !self.escaped && !shows_all_typed_keys && self.raw_keys.len() <= MAX_WORD_LETTERS;
        let (typed_keys, typed_count) = copy_keys(&self.raw_keys);
        let showed_doubled_key_word = self.shows_doubled_key_word();
        let deletes_tone_carrier =
            self.word.tone_position(self.config.tone_style) == Some(last_index);
        self.word.pop();
        if deletes_tone_carrier {
            self.word.set_tone(0);
        }
        self.last_mapped_key = None;
        self.fast_guard &= !(GUARD_MAPPED | GUARD_ESCAPE | GUARD_RESUMED_LITERAL);
        self.tone_undo_key_index = NO_TONE_UNDO;
        self.undo_apart = false;
        if self.word.letters.is_empty() {
            let open_square = self.open_square_brackets;
            let open_curly = self.open_curly_braces;
            let after_symbol = self.after_symbol;
            let code_prefix = self.code_prefix;
            let last_pass_char = self.last_pass_char;
            let boundaries = self.boundaries_after_previous_word;
            self.reset();
            self.open_square_brackets = open_square;
            self.open_curly_braces = open_curly;
            self.after_symbol = after_symbol;
            self.code_prefix = code_prefix;
            self.last_pass_char = last_pass_char;
            self.boundaries_after_previous_word = boundaries;
            return KeyResult::Composing;
        }
        self.drop_tone_without_vowels();
        self.refresh_preedit();
        // What is left is what the user sees; it becomes the text to restore.
        self.raw_keys.clear();
        self.raw_keys.extend(self.preedit.chars());
        if was_resumed_literal {
            self.set_guard(GUARD_FROZEN, true);
            self.set_guard(GUARD_REPLAY, false);
        } else {
            let frozen = self.validity() == Validity::Invalid;
            self.set_guard(GUARD_FROZEN, frozen);
            self.set_guard(GUARD_REPLAY, shows_typed_keys);
        }
        if keys_can_be_typed_again && let Some(keys_before_last) = typed_count.checked_sub(1) {
            self.keep_typed_keys_that_show_the_same(&typed_keys[..keys_before_last]);
        }
        self.ends_as_shown = showed_doubled_key_word && !self.shows_doubled_key_word();
        KeyResult::Composing
    }

    /// The backspace has left `preedit` as the text to keep. When the typed keys without
    /// the last one type exactly that text, the word is rebuilt from them, so a letter that
    /// a doubled mark key hid is still known when the word ends ("different" shows
    /// "diferent"; deleting the t and typing it again must not lose the second f).
    fn keep_typed_keys_that_show_the_same(&mut self, keys: &[char]) {
        let after_symbol = self.after_symbol;
        let config = self.config;
        let mut trial = self
            .trial
            .take()
            .unwrap_or_else(|| Box::new(Engine::new(config)));
        trial.config = config;
        let shows_the_same = trial.replay_keys(keys, after_symbol) && trial.preedit == self.preedit;
        self.trial = Some(trial);
        if shows_the_same {
            self.replay_keys(keys, after_symbol);
        }
    }

    pub fn process_key(&mut self, key: char) -> KeyResult {
        match self.process_key_ref(key) {
            KeyResultRef::Composing => KeyResult::Composing,
            KeyResultRef::Commit(text) => KeyResult::Commit(text.to_owned()),
            KeyResultRef::PassThrough => KeyResult::PassThrough,
        }
    }

    /// Borrowed zero-allocation counterpart of `process_key`.
    pub fn process_key_ref(&mut self, key: char) -> KeyResultRef<'_> {
        let mut previously_mapped = None;
        if self.fast_guard != 0 {
            if self.fast_guard & GUARD_APOSTROPHE != 0 {
                self.fast_guard &= !GUARD_APOSTROPHE;
                if is_letter(key) {
                    return self.resolve_apostrophe_contraction(key);
                }
                let open_square = self.open_square_brackets;
                let open_curly = self.open_curly_braces;
                self.preedit.pop();
                self.build_committed_word(false, false);
                self.open_square_brackets = open_square;
                self.open_curly_braces = open_curly;
                self.committed.push('\'');
                self.committed.push(key);
                self.update_open_brackets_for_str_current();
                self.after_symbol = !key.is_whitespace();
                self.last_pass_char = key;
                self.code_prefix = if key.is_ascii_digit() {
                    CODE_PREFIX_DIGIT_AFTER_PREFIX
                } else {
                    CODE_PREFIX_NONE
                };
                return KeyResultRef::Commit(&self.committed);
            }
            if self.fast_guard == GUARD_FROZEN {
                if self.word.letters.len() >= MAX_WORD_LETTERS || !is_letter(key) {
                    return self.finish_with_boundary_ref(key);
                }
                if !self.key_undone && self.word.tone == 0 {
                    self.word.push_frozen(Letter::plain(key));
                    self.raw_keys.push(key);
                    self.ends_as_shown = false;
                    self.preedit.push(key);
                    return KeyResultRef::Composing;
                }
                return self.append_literal_ref(key);
            }
            if self.fast_guard & GUARD_REPLAY != 0 {
                let was_resumed_literal = self.fast_guard & GUARD_RESUMED_LITERAL != 0;
                self.fast_guard &= !(GUARD_REPLAY | GUARD_RESUMED_LITERAL);
                if self.key_edits_word(key) {
                    self.replay_raw_keys_for(key, was_resumed_literal);
                }
            }
            if self.fast_guard & GUARD_MAPPED != 0 {
                self.fast_guard &= !GUARD_MAPPED;
                previously_mapped = self.last_mapped_key.take();
            }
            if self.word.letters.len() >= MAX_WORD_LETTERS {
                return self.finish_with_boundary_ref(key);
            }
            if self.fast_guard & GUARD_ESCAPE != 0 {
                self.fast_guard &= !GUARD_ESCAPE;
                return self.append_literal_ref(key);
            }
            if self.is_frozen() {
                if !is_letter(key) {
                    return self.finish_with_boundary_ref(key);
                }
                return self.append_literal_ref(key);
            }
        } else if self.word.letters.len() >= MAX_WORD_LETTERS {
            return self.finish_with_boundary_ref(key);
        }
        if self.word.letters.is_empty() && self.code_prefix != CODE_PREFIX_NONE && is_letter(key) {
            let freeze_code = matches!(
                self.code_prefix,
                CODE_PREFIX_HASH | CODE_PREFIX_DIGIT_AFTER_PREFIX
            ) || (self.code_prefix == CODE_PREFIX_LEADING_ZERO
                && matches!(key, 'x' | 'X'));
            self.code_prefix = CODE_PREFIX_NONE;
            if freeze_code {
                self.word.push(Letter::plain(key));
                self.raw_keys.push(key);
                self.preedit.push(key);
                self.fast_guard |= GUARD_FROZEN;
                self.ends_as_shown = false;
                return KeyResultRef::Composing;
            }
        }
        let action = action_for(self.config.input_method, key);
        if self.word.letters.is_empty() && !is_letter(key) && action != Action::Boundary {
            self.code_prefix = CODE_PREFIX_NONE;
        }
        match action {
            Action::Boundary => {
                let starts_with_bracket =
                    matches!(self.raw_keys.first(), Some('[' | '{' | ']' | '}'));
                if key == '\''
                    && !starts_with_bracket
                    && self.is_composing()
                    && !self.is_frozen()
                    && self.transformed
                    && self.config.restore_invalid_word
                    && self.config.spell_check
                    && self.word.letters.len() < MAX_WORD_LETTERS
                {
                    self.fast_guard |= GUARD_APOSTROPHE;
                    self.preedit.push('\'');
                    return KeyResultRef::Composing;
                }
                return self.finish_with_boundary_ref(key);
            }
            Action::PlainLetter => {
                self.word.push(Letter::plain(key));
                self.raw_keys.push(key);
                self.ends_as_shown = false;
                self.after_plain_push(key);
                return KeyResultRef::Composing;
            }
            Action::Escape => return self.start_escape_ref(key),
            _ => {}
        }
        if let Action::MapLetter { base, .. } = action
            && self.pop_matching_mapped_letter(key, base as char, previously_mapped)
        {
            return self.finish_undone_bracket_ref(key);
        }
        let consumed = if self.word.letters.is_empty()
            && !matches!(action, Action::TelexW | Action::MapLetter { .. })
        {
            false
        } else if let Action::Tone(tone) = action
            && tone != 0
            && self.word.tone != tone
        {
            if self.try_apply_new_tone(tone) {
                self.transformed = true;
                self.raw_keys.push(key);
                self.ends_as_shown = false;
                self.refresh_preedit();
                return KeyResultRef::Composing;
            }
            false
        } else {
            self.apply_action(action, key, previously_mapped)
        };
        if !consumed {
            if !is_letter(key) {
                return self.finish_with_boundary_ref(key);
            }
            self.word.push(Letter::plain(key));
            self.raw_keys.push(key);
            self.ends_as_shown = false;
            self.after_plain_push(key);
            return KeyResultRef::Composing;
        }
        self.raw_keys.push(key);
        self.ends_as_shown = false;
        self.after_change();
        KeyResultRef::Composing
    }

    #[cold]
    fn start_escape_ref(&mut self, key: char) -> KeyResultRef<'_> {
        if !self.is_composing() {
            return self.finish_with_boundary_ref(key);
        }
        self.fast_guard |= GUARD_ESCAPE;
        self.escaped = true;
        KeyResultRef::Composing
    }

    /// A letter, or a key the input method turns into a mark or tone; not a boundary.
    fn key_edits_word(&self, key: char) -> bool {
        !matches!(
            action_for(self.config.input_method, key),
            Action::Boundary | Action::Escape
        )
    }

    #[cold]
    fn resolve_apostrophe_contraction(&mut self, key: char) -> KeyResultRef<'_> {
        self.restore_typed_keys();
        self.word.push(Letter::plain('\''));
        self.raw_keys.push('\'');
        self.word.push(Letter::plain(key));
        self.raw_keys.push(key);
        self.fast_guard |= GUARD_FROZEN;
        self.ends_as_shown = false;
        self.refresh_preedit();
        KeyResultRef::Composing
    }

    #[cold]
    fn replay_raw_keys(&mut self) {
        let (keys, count) = copy_keys(&self.raw_keys);
        let after_symbol = self.after_symbol;
        self.replay_keys(&keys[..count], after_symbol);
    }

    /// Replays raw keys unless the user already backspaced into a frozen word and is now
    /// pressing a different tone key (`text<s` stays `texs` instead of turning into `té`).
    #[cold]
    fn replay_raw_keys_for(&mut self, next_key: char, was_resumed_literal: bool) {
        if !was_resumed_literal
            && let Action::Tone(new_tone) = action_for(self.config.input_method, next_key)
            && new_tone != 0
        {
            let (keys, count) = copy_keys(&self.raw_keys);
            let after_symbol = self.after_symbol;
            let config = self.config;
            let mut trial = self
                .trial
                .take()
                .unwrap_or_else(|| Box::new(Engine::new(config)));
            trial.config = config;
            let replayed = trial.replay_keys(&keys[..count], after_symbol);
            let overwrites_existing_tone =
                replayed && trial.word.tone != 0 && trial.word.tone != new_tone;
            self.trial = Some(trial);
            if overwrites_existing_tone {
                return;
            }
        }
        self.replay_raw_keys();
    }

    /// Rebuilds the word as if `keys` had just been typed. A Vietnamese character, which the
    /// keys hold once a backspace has turned them into the shown text, goes back in as its
    /// letter and tone. Returns false when a key would have ended the word.
    fn replay_keys(&mut self, keys: &[char], after_symbol: bool) -> bool {
        let open_square = self.open_square_brackets;
        let open_curly = self.open_curly_braces;
        self.reset();
        self.open_square_brackets = open_square;
        self.open_curly_braces = open_curly;
        self.after_symbol = after_symbol;
        for &key in keys {
            if !self.replay_key(key) {
                self.reset();
                self.open_square_brackets = open_square;
                self.open_curly_braces = open_curly;
                return false;
            }
        }
        true
    }

    fn replay_key(&mut self, key: char) -> bool {
        let decomposed = if key.is_ascii() {
            None
        } else {
            Letter::from_vietnamese_char(key)
        };
        let Some((letter, tone)) = decomposed else {
            if !self.is_composing() && !self.key_edits_word(key) {
                return false;
            }
            return matches!(self.process_key_ref(key), KeyResultRef::Composing);
        };
        self.word.push(letter);
        if tone != 0 {
            self.word.set_tone(tone);
        }
        self.raw_keys.push(key);
        self.transformed |= letter.mark != Mark::None || tone != 0;
        self.after_change();
        true
    }

    /// The host is deleting the character before the cursor while no word is composing.
    fn step_back_toward_previous_word(&mut self) {
        match self.boundaries_after_previous_word {
            0 => {}
            1 => self.resume_previous_word(),
            count => self.boundaries_after_previous_word = count - 1,
        }
    }

    /// Makes the previous word the composing word again, exactly as it was shown.
    #[cold]
    fn resume_previous_word(&mut self) {
        let (keys, count) = copy_keys(&self.previous_word_keys);
        let keys = &keys[..count];
        let expected_text = self.committed[..self.previous_word_len].to_owned();
        let replayed = self.replay_keys(keys, self.previous_word_after_symbol);
        if replayed && self.preedit == expected_text {
            return;
        }
        if expected_text.chars().eq(keys.iter().copied()) {
            // Given back as typed when it was finished ("coffee"): show it as typed, and let
            // the next key that edits it rebuild it from the keys.
            self.show_keys_as_typed(keys);
            return;
        }
        // A macro replaced the word; its text is not something the keys can rebuild.
        self.reset();
    }

    fn show_keys_as_typed(&mut self, keys: &[char]) {
        let after_symbol = self.previous_word_after_symbol;
        let open_square = self.open_square_brackets;
        let open_curly = self.open_curly_braces;
        self.reset();
        self.open_square_brackets = open_square;
        self.open_curly_braces = open_curly;
        self.after_symbol = after_symbol;
        self.raw_keys.extend_from_slice(keys);
        for &key in keys {
            self.word.push(Letter::plain(key));
        }
        self.refresh_preedit();
        let frozen = self.validity() == Validity::Invalid;
        self.set_guard(GUARD_FROZEN, frozen);
        self.fast_guard |= GUARD_REPLAY | GUARD_RESUMED_LITERAL;
    }

    fn append_literal_ref(&mut self, key: char) -> KeyResultRef<'_> {
        self.word.push(Letter::plain(key));
        self.raw_keys.push(key);
        self.fast_guard |= GUARD_FROZEN;
        self.ends_as_shown = false;
        let restored = self.key_undone && self.restore_if_doubled_key_word();
        if !restored && self.word.tone == 0 {
            self.preedit.push(key);
        } else {
            self.refresh_preedit();
        }
        KeyResultRef::Composing
    }

    fn finish_with_boundary_ref(&mut self, key: char) -> KeyResultRef<'_> {
        if !self.is_composing() {
            let boundaries = self.boundaries_after_previous_word;
            let previous_code_prefix = self.code_prefix;
            let previous_after_symbol = self.after_symbol;
            let open_square = self.open_square_brackets;
            let open_curly = self.open_curly_braces;
            self.reset();
            self.open_square_brackets = open_square;
            self.open_curly_braces = open_curly;
            self.update_open_brackets_for_char(key);
            self.after_symbol = !key.is_whitespace();
            self.last_pass_char = key;
            self.code_prefix = if key == '#' {
                CODE_PREFIX_HASH
            } else if key.is_ascii_digit() {
                if matches!(
                    previous_code_prefix,
                    CODE_PREFIX_HASH | CODE_PREFIX_DIGIT_AFTER_PREFIX
                ) {
                    CODE_PREFIX_DIGIT_AFTER_PREFIX
                } else if key == '0'
                    && !previous_after_symbol
                    && previous_code_prefix == CODE_PREFIX_NONE
                {
                    CODE_PREFIX_LEADING_ZERO
                } else {
                    CODE_PREFIX_NONE
                }
            } else {
                CODE_PREFIX_NONE
            };
            if boundaries > 0 && boundaries < MAX_BOUNDARIES_AFTER_WORD {
                self.boundaries_after_previous_word = boundaries + 1;
            }
            return KeyResultRef::PassThrough;
        }
        let can_rebuild = !self.escaped && self.raw_keys.len() <= MAX_WORD_LETTERS;
        let saved_after_symbol = self.after_symbol;
        let open_square = self.open_square_brackets;
        let open_curly = self.open_curly_braces;
        let force_restore_bracket = self.should_restore_bracket_word(key);
        let force_restore_digit_token = self.should_restore_digit_token(key);
        self.build_committed_word(
            can_rebuild,
            force_restore_bracket || force_restore_digit_token,
        );
        self.open_square_brackets = open_square;
        self.open_curly_braces = open_curly;
        let word_len = self.committed.len();
        self.committed.push(key);
        self.update_open_brackets_for_str_current();
        if can_rebuild {
            self.previous_word_after_symbol = saved_after_symbol;
            self.previous_word_len = word_len;
            self.boundaries_after_previous_word = 1;
        } else {
            self.previous_word_keys.clear();
            self.previous_word_len = 0;
        }
        self.after_symbol = !key.is_whitespace();
        self.last_pass_char = key;
        self.code_prefix = if key.is_ascii_digit() {
            CODE_PREFIX_DIGIT_AFTER_PREFIX
        } else {
            CODE_PREFIX_NONE
        };
        KeyResultRef::Commit(&self.committed)
    }

    fn update_open_brackets_for_char(&mut self, key: char) {
        match key {
            '[' => self.open_square_brackets = self.open_square_brackets.saturating_add(1).min(16),
            ']' => self.open_square_brackets = self.open_square_brackets.saturating_sub(1),
            '{' => self.open_curly_braces = self.open_curly_braces.saturating_add(1).min(16),
            '}' => self.open_curly_braces = self.open_curly_braces.saturating_sub(1),
            '\n' | '\r' => {
                self.open_square_brackets = 0;
                self.open_curly_braces = 0;
            }
            _ => {}
        }
    }

    fn update_open_brackets_for_str_current(&mut self) {
        let mut open_square = self.open_square_brackets;
        let mut open_curly = self.open_curly_braces;
        for &byte in self.committed.as_bytes() {
            match byte {
                b'[' => open_square = open_square.saturating_add(1).min(16),
                b']' => open_square = open_square.saturating_sub(1),
                b'{' => open_curly = open_curly.saturating_add(1).min(16),
                b'}' => open_curly = open_curly.saturating_sub(1),
                b'\n' | b'\r' => {
                    open_square = 0;
                    open_curly = 0;
                }
                _ => {}
            }
        }
        self.open_square_brackets = open_square;
        self.open_curly_braces = open_curly;
    }

    fn finish_undone_bracket_ref(&mut self, key: char) -> KeyResultRef<'_> {
        let open_square = self.open_square_brackets;
        let open_curly = self.open_curly_braces;
        self.committed.clear();
        if !self.word.letters.is_empty() {
            self.refresh_preedit();
            self.committed.push_str(&self.preedit);
        }
        self.committed.push(key);
        self.reset();
        self.open_square_brackets = open_square;
        self.open_curly_braces = open_curly;
        self.update_open_brackets_for_char(key);
        self.after_symbol = true;
        self.last_pass_char = key;
        KeyResultRef::Commit(&self.committed)
    }

    fn should_restore_digit_token(&self, boundary_key: char) -> bool {
        if !boundary_key.is_ascii_digit()
            || !matches!(
                self.config.input_method,
                InputMethod::Telex | InputMethod::SimpleTelex
            )
            || !self.config.restore_invalid_word
            || !self.config.spell_check
            || !self.transformed
        {
            return false;
        }
        if self.key_undone {
            return true;
        }
        if self.word.mark_bits & (MARK_BIT_ROOF | MARK_BIT_STROKE) != 0
            || (self.word.mark_bits != 0 && self.word.tone != 0)
        {
            return false;
        }
        let layout = self.word.layout();
        if layout.vowel_len() != 1 {
            return false;
        }
        let is_open_syllable = layout.vowel_end == self.word.letters.len();
        if is_open_syllable {
            return true;
        }
        self.word.mark_bits == 0
            && self.raw_keys.last().is_some_and(|&last| {
                matches!(
                    action_for(self.config.input_method, last),
                    Action::PlainLetter
                )
            })
    }

    fn should_restore_bracket_word(&self, boundary_key: char) -> bool {
        if !self.config.restore_invalid_word || !self.config.spell_check || !self.transformed {
            return false;
        }
        if !self
            .word
            .letters
            .first()
            .is_some_and(|letter| letter.mark == Mark::Hook)
        {
            return false;
        }
        let first = self.raw_keys.first().copied();
        if (first == Some('[') && boundary_key == ']')
            || (first == Some('{') && boundary_key == '}')
        {
            return true;
        }
        if matches!(self.raw_keys.as_slice(), ['{'] | ['}']) {
            return true;
        }
        self.raw_keys.as_slice() == ['[']
            && (boundary_key == ' '
                || boundary_key.is_ascii_digit()
                || matches!(boundary_key, '"' | '\'' | '(' | '[' | '{' | '-' | '+' | '`'))
    }

    /// Populates `self.committed` with the finished word (swapping `preedit` in place without
    /// copying on the common path) and resets the composing state.
    #[inline]
    fn build_committed_word(&mut self, save_keys: bool, force_restore_bracket: bool) {
        let gives_back_typed_keys = self.transformed
            && !self.ends_as_shown
            && (force_restore_bracket
                || self.should_restore_unfinished_word()
                || self.should_give_back_english_word());
        if gives_back_typed_keys {
            self.committed.clear();
            self.committed.extend(self.raw_keys.iter());
        } else {
            std::mem::swap(&mut self.preedit, &mut self.committed);
        }
        if self.config.macro_enabled
            && let Some(expanded) = self.expand_macro(&self.committed)
        {
            self.committed.clear();
            self.committed.push_str(&expanded);
        }
        if save_keys {
            std::mem::swap(&mut self.raw_keys, &mut self.previous_word_keys);
        }
        self.reset();
    }

    /// A word that carries marks but stops short of a Vietnamese word, like
    /// "tién" for "tiens", is given back as typed.
    fn should_restore_unfinished_word(&self) -> bool {
        self.config.restore_invalid_word
            && self.config.spell_check
            && self.transformed
            && self.word.has_marks()
            && self.word.analyze() != Validity::Valid
    }

    #[cold]
    fn expand_macro(&self, typed: &str) -> Option<String> {
        let lowercase = typed.to_lowercase();
        let (_, replacement) = self
            .macros
            .iter()
            .find(|(shortcut, _)| *shortcut == lowercase)?;
        let letter_count = typed
            .chars()
            .filter(|character| character.is_alphabetic())
            .count();
        let all_upper = typed
            .chars()
            .filter(|character| character.is_alphabetic())
            .all(char::is_uppercase);
        if letter_count > 1 && all_upper {
            return Some(replacement.to_uppercase());
        }
        Some(replacement.clone())
    }

    fn validity(&self) -> Validity {
        if self.config.spell_check {
            self.word.analyze()
        } else {
            Validity::Valid
        }
    }

    fn refresh_preedit(&mut self) {
        self.preedit.clear();
        self.word.render(self.config.tone_style, &mut self.preedit);
        if self.fast_guard & GUARD_APOSTROPHE != 0 {
            self.preedit.push('\'');
        }
    }

    fn drop_tone_without_vowels(&mut self) {
        if self.word.tone != 0 && !self.word.has_vowels() {
            self.word.set_tone(0);
        }
    }

    /// ưo and uơ followed by a final consonant, or by i or u, are always ươ.
    /// Returns true if a mark was modified.
    fn complete_horn_pair(&mut self) -> bool {
        if self.word.mark_bits & MARK_BIT_HOOK == 0
            || self.word.vowel_bits & (VOWEL_BIT_U | VOWEL_BIT_O) != (VOWEL_BIT_U | VOWEL_BIT_O)
        {
            return false;
        }
        let w_followed_by_tone = self.raw_keys.len() >= 2
            && matches!(self.raw_keys[0], 'w' | 'W')
            && matches!(
                action_for(self.config.input_method, self.raw_keys[1]),
                Action::Tone(1..=5)
            );
        if w_followed_by_tone {
            return false;
        }
        let layout = self.word.layout();
        let has_final = layout.vowel_end < self.word.letters.len();
        let glide_follows = layout.vowel_len() == 3
            && matches!(self.word.letters[layout.vowel_start + 2].base, 'i' | 'u');
        let completes = match layout.vowel_len() {
            2 => has_final,
            3 => glide_follows,
            _ => false,
        };
        if !completes {
            return false;
        }
        let first = self.word.letters[layout.vowel_start];
        let second = self.word.letters[layout.vowel_start + 1];
        let is_u_o = first.base == 'u' && second.base == 'o';
        let one_horned = (first.mark == Mark::Hook) != (second.mark == Mark::Hook);
        if is_u_o && one_horned && second.mark != Mark::Roof {
            self.word.set_horn_pair(layout.vowel_start);
            return true;
        }
        false
    }

    fn after_plain_push(&mut self, key: char) {
        if !self.transformed {
            if self.config.spell_check && self.word.analyze() == Validity::Invalid {
                self.fast_guard |= GUARD_FROZEN;
            }
            self.preedit.push(key);
            return;
        }
        let horn_changed = self.complete_horn_pair();
        self.drop_tone_without_vowels();
        let restored = if self.config.spell_check {
            self.freeze_or_restore_if_needed()
        } else {
            false
        };
        if !horn_changed && !restored && self.word.tone == 0 {
            self.preedit.push(key);
        } else {
            self.refresh_preedit();
        }
    }

    fn after_change(&mut self) {
        self.complete_horn_pair();
        self.drop_tone_without_vowels();
        if self.config.spell_check {
            self.freeze_or_restore_if_needed();
        }
        self.refresh_preedit();
    }

    fn freeze_or_restore_if_needed(&mut self) -> bool {
        if self.key_undone && self.restore_if_doubled_key_word() {
            self.fast_guard |= GUARD_FROZEN;
            return true;
        }
        if self.word.analyze() == Validity::Invalid {
            let restored = if self.config.restore_invalid_word && self.word.has_marks() {
                self.restore_typed_keys();
                true
            } else {
                false
            };
            self.fast_guard |= GUARD_FROZEN;
            restored
        } else {
            false
        }
    }

    /// "pass" reaches the engine as "pas" after the second s undoes the tone;
    /// when the raw keys spell a known English word, or a letter follows a z that removed a
    /// tone ("arizona"), give the keys back.
    fn restore_if_doubled_key_word(&mut self) -> bool {
        let applies =
            self.config.restore_invalid_word && self.config.spell_check && self.key_undone;
        if !applies {
            return false;
        }
        // A word on the English list is only given back when it ends (`finish_word`): while
        // typing, "mess" then "a" is "mesa", the doubled key just taking its mark off.
        let foreign = self.undo_apart || self.letter_follows_doubled_tone_key();
        if !foreign {
            return false;
        }
        self.restore_typed_keys();
        true
    }

    /// "pass" shows "pas" while typing (the second s undoes the tone); when the word ends
    /// and its keys are on the English list, they are given back as typed.
    #[cold]
    fn should_give_back_english_word(&self) -> bool {
        self.config.restore_invalid_word
            && self.config.spell_check
            && self.key_undone
            && english_rule_holds(
                self.raw_keys.iter().copied(),
                english::is_doubled_key_word_form,
            )
            && !self.shows_doubled_key_word()
    }

    /// The word on screen already starts with such a word: the key was pressed a third time
    /// to put the letter back ("passs" shows "pass", "masssa" shows "massa"), so the keys
    /// hold one letter too many.
    fn shows_doubled_key_word(&self) -> bool {
        english_rule_holds(self.preedit.chars(), english::begins_with_a_listed_word)
    }

    /// A letter typed after a doubled tone key, other than another tone key: "ss" then "a"
    /// is a foreign word, while "asss" and "assf" keep undoing and toning as before.
    fn letter_follows_doubled_tone_key(&self) -> bool {
        if self.tone_undo_key_index == NO_TONE_UNDO {
            return false;
        }
        let undo_index = usize::from(self.tone_undo_key_index);
        let Some(&last_key) = self.raw_keys.last() else {
            return false;
        };
        let typed_after_undo = self.raw_keys.len() > undo_index + 1;
        let is_tone_key = matches!(
            action_for(self.config.input_method, last_key),
            Action::Tone(_)
        );
        typed_after_undo && last_key.is_alphabetic() && !is_tone_key
    }

    #[cold]
    fn restore_typed_keys(&mut self) {
        self.word.clear();
        for &key in &self.raw_keys {
            self.word.push(Letter::plain(key));
        }
    }

    /// Applies a new non-zero tone directly when valid, avoiding `after_change` rescans.
    #[inline]
    fn try_apply_new_tone(&mut self, tone: u8) -> bool {
        if !self.word.has_vowels() {
            return false;
        }
        if self.config.spell_check {
            let validity = self.word.analyze();
            if validity == Validity::Invalid
                || (!self.config.free_tone_placement && validity == Validity::Incomplete)
                || (matches!(tone, 2..=4) && self.word.ends_with_stop_final())
            {
                return false;
            }
        }
        self.word.tone = tone;
        true
    }

    fn apply_action(&mut self, action: Action, key: char, previously_mapped: Option<char>) -> bool {
        let consumed = match action {
            Action::Tone(tone) => self.apply_tone(tone, key),
            Action::Roof(target) => self.apply_roof(target, key),
            Action::Hook(kind) => self.apply_hook(kind, key),
            Action::Stroke => self.apply_stroke(key),
            Action::TelexW => self.apply_telex_w(key, previously_mapped),
            Action::MapLetter { base, upper } => {
                self.apply_mapped_letter(key, base as char, upper, previously_mapped)
            }
            Action::Escape | Action::PlainLetter | Action::Boundary => false,
        };
        self.transformed |= consumed;
        consumed
    }

    /// Undoing a mark types the key that asked for it.
    fn undo_with_literal(&mut self, key: char) {
        self.key_undone = true;
        let follows_same_key = self
            .raw_keys
            .last()
            .is_some_and(|previous| previous.to_lowercase().eq(key.to_lowercase()));
        self.undo_apart |= !follows_same_key;
        self.word.push(Letter::plain(key));
    }

    fn apply_tone(&mut self, tone: u8, key: char) -> bool {
        if !self.word.has_vowels() {
            return false;
        }
        if tone == 0 {
            let had_tone = self.word.tone != 0;
            self.word.set_tone(0);
            if had_tone {
                // Like a doubled tone key: a letter after it means the z was a letter of a
                // foreign word ("arizona", "isuzu").
                self.key_undone = true;
                self.tone_undo_key_index =
                    self.raw_keys.len().min(usize::from(NO_TONE_UNDO - 1)) as u8;
            }
            return had_tone;
        }
        let refuses_incomplete = self.config.spell_check && !self.config.free_tone_placement;
        if refuses_incomplete && self.validity() == Validity::Incomplete {
            return false;
        }
        if self.word.tone == tone {
            self.word.set_tone(0);
            // As in Unikey, the doubled key stays one letter whatever follows: "tassk" is
            // "task". Only words on the English list come back with both ("lesson").
            self.undo_with_literal(key);
            return true;
        }
        if self.config.spell_check && matches!(tone, 2..=4) && self.word.ends_with_stop_final() {
            return false;
        }
        if self.validity() == Validity::Invalid {
            return false;
        }
        self.word.tone = tone;
        true
    }

    /// With free placement any letter may be marked; without it only the last.
    fn may_mark(&self, index: usize) -> bool {
        self.config.free_tone_placement || index + 1 == self.word.letters.len()
    }

    fn apply_roof(&mut self, target: u8, key: char) -> bool {
        let wanted_bits = match target {
            b'a' => VOWEL_BIT_A,
            b'e' => VOWEL_BIT_E,
            b'o' => VOWEL_BIT_O,
            _ => VOWEL_BIT_A | VOWEL_BIT_E | VOWEL_BIT_O,
        };
        if self.word.vowel_bits & wanted_bits == 0 {
            return false;
        }
        let layout = self.word.layout();
        let wanted = |letter: Letter| {
            matches!(letter.base, 'a' | 'e' | 'o') && (target == 0 || target as char == letter.base)
        };
        for index in layout.vowel_start..layout.vowel_end {
            let letter = self.word.letters[index];
            if wanted(letter)
                && letter.mark == Mark::None
                && self.may_mark(index)
                && self.try_add_roof(index)
            {
                return true;
            }
        }
        for index in layout.vowel_start..layout.vowel_end {
            let letter = self.word.letters[index];
            if wanted(letter) && letter.mark == Mark::Roof {
                self.word.set_mark(index, Mark::None);
                self.undo_with_literal(key);
                return true;
            }
        }
        false
    }

    /// Puts a circumflex on the unmarked letter at `index`.
    fn try_add_roof(&mut self, index: usize) -> bool {
        let saved_letter = self.word.letters[index];
        self.word.set_mark(index, Mark::Roof);
        if self.validity() != Validity::Invalid {
            return true;
        }
        self.word.restore_letter(index, saved_letter);
        false
    }

    fn apply_hook(&mut self, kind: HookKind, key: char) -> bool {
        let wanted_bits = match kind {
            HookKind::All => VOWEL_BIT_A | VOWEL_BIT_O | VOWEL_BIT_U,
            HookKind::HornOnly => VOWEL_BIT_O | VOWEL_BIT_U,
            HookKind::BreveOnly => VOWEL_BIT_A,
        };
        if self.word.vowel_bits & wanted_bits == 0 {
            return false;
        }
        let layout = self.word.layout();
        if kind != HookKind::BreveOnly && self.is_u_o_pair(layout) {
            return self.apply_hook_to_u_o(layout, key);
        }
        let takes_hook = |letter: Letter| match kind {
            HookKind::All => matches!(letter.base, 'a' | 'o' | 'u'),
            HookKind::HornOnly => matches!(letter.base, 'o' | 'u'),
            HookKind::BreveOnly => letter.base == 'a',
        } && letter.is_vowel();
        for index in layout.vowel_start..layout.vowel_end {
            let letter = self.word.letters[index];
            if !takes_hook(letter) || letter.mark != Mark::None || !self.may_mark(index) {
                continue;
            }
            self.word.set_mark(index, Mark::Hook);
            if self.validity() != Validity::Invalid {
                return true;
            }
            self.word.restore_letter(index, letter);
        }
        for index in layout.vowel_start..layout.vowel_end {
            let letter = self.word.letters[index];
            if takes_hook(letter) && letter.mark == Mark::Hook {
                self.word.set_mark(index, Mark::None);
                self.undo_with_literal(key);
                return true;
            }
        }
        false
    }

    fn is_u_o_pair(&self, layout: word::Layout) -> bool {
        if layout.vowel_len() < 2 {
            return false;
        }
        let first = self.word.letters[layout.vowel_start];
        let second = self.word.letters[layout.vowel_start + 1];
        first.base == 'u' && second.base == 'o'
    }

    /// The u-o pair takes its horn on both letters (ươ), or on the o alone in
    /// "thuơ"; a second press removes both. An existing circumflex (uô) is left alone.
    fn apply_hook_to_u_o(&mut self, layout: word::Layout, key: char) -> bool {
        let first_index = layout.vowel_start;
        let saved = [
            self.word.letters[first_index],
            self.word.letters[first_index + 1],
        ];
        if saved[0].mark == Mark::Roof || saved[1].mark == Mark::Roof {
            return false;
        }
        let horned = [saved[0].mark == Mark::Hook, saved[1].mark == Mark::Hook];
        if horned == [true, true] {
            self.word.set_mark(first_index, Mark::None);
            self.word.set_mark(first_index + 1, Mark::None);
            self.undo_with_literal(key);
            return true;
        }
        if !self.may_mark(first_index + 1) {
            return false;
        }
        let horn_on_o_only = layout.vowel_len() == 2
            && layout.vowel_end == self.word.letters.len()
            && self.has_initial_th(layout)
            && horned == [false, false];
        self.word.set_mark(first_index + 1, Mark::Hook);
        if !horn_on_o_only {
            self.word.set_mark(first_index, Mark::Hook);
        }
        if self.validity() != Validity::Invalid {
            return true;
        }
        self.word.restore_letter(first_index, saved[0]);
        self.word.restore_letter(first_index + 1, saved[1]);
        false
    }

    fn has_initial_th(&self, layout: word::Layout) -> bool {
        let initial = &self.word.letters[..layout.vowel_start];
        initial.len() == 2 && initial[0].base == 't' && initial[1].base == 'h'
    }

    fn apply_stroke(&mut self, key: char) -> bool {
        let Some(&first) = self.word.letters.first() else {
            return false;
        };
        let is_lone_initial_d = first.base == 'd'
            && matches!(first.mark, Mark::None | Mark::Stroke)
            && (self.word.letters.len() == 1 || self.word.letters[1].is_vowel());
        if !is_lone_initial_d {
            return false;
        }
        if first.mark == Mark::Stroke {
            self.word.set_mark(0, Mark::None);
            // A late d undoes đ from anywhere in the word ("ddad" gives "dad"), so it is not
            // a sign of a foreign word the way a far-off tone or roof key is.
            let undo_apart_before = self.undo_apart;
            self.undo_with_literal(key);
            self.undo_apart = undo_apart_before;
            return true;
        }
        if !self.config.free_tone_placement && self.word.letters.len() != 1 {
            return false;
        }
        self.word.set_initial_stroke();
        true
    }

    fn apply_telex_w(&mut self, key: char, previously_mapped: Option<char>) -> bool {
        if self.undo_mapped_letter(key, 'u', previously_mapped) {
            return true;
        }
        if self.apply_hook(HookKind::All, key) {
            return true;
        }
        self.push_mapped_letter(key, 'u', key.is_uppercase())
    }

    fn apply_mapped_letter(
        &mut self,
        key: char,
        base: char,
        upper: bool,
        _previously_mapped: Option<char>,
    ) -> bool {
        let closes_open_bracket = (key == ']' && self.open_square_brackets > 0)
            || (key == '}' && self.open_curly_braces > 0);
        if closes_open_bracket || (self.after_symbol && !self.is_composing()) {
            // "a[0]", "){", "- [ ]", and "array[n]" are code or markdown, not ơ and ư.
            return false;
        }
        self.push_mapped_letter(key, base, upper)
    }

    fn pop_matching_mapped_letter(
        &mut self,
        key: char,
        base: char,
        previously_mapped: Option<char>,
    ) -> bool {
        let same_key = previously_mapped == key.to_lowercase().next();
        let Some(&last) = self.word.letters.last() else {
            return false;
        };
        if !same_key || last.base != base || last.mark != Mark::Hook {
            return false;
        }
        self.word.pop();
        true
    }

    /// Pressing a mapped key twice turns the mapped letter back into the key.
    fn undo_mapped_letter(
        &mut self,
        key: char,
        base: char,
        previously_mapped: Option<char>,
    ) -> bool {
        if !self.pop_matching_mapped_letter(key, base, previously_mapped) {
            return false;
        }
        self.undo_with_literal(key);
        true
    }

    fn push_mapped_letter(&mut self, key: char, base: char, upper: bool) -> bool {
        self.word.push(Letter::new(base, Mark::Hook, upper));
        if self.validity() == Validity::Invalid {
            self.word.pop();
            return false;
        }
        self.last_mapped_key = key.to_lowercase().next();
        self.set_guard(GUARD_MAPPED, self.last_mapped_key.is_some());
        true
    }
}
