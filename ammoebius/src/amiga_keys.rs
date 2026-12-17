//! Amiga keyboard: the right Alt key (AltGr) is the Amiga's Alt key.
//!
//! Right Alt + key types the character from the Amiga USA keymap's Alt layer (A æ, S ß, O ø, 1 ¹, L £...;
//! with Shift: Æ § Ø...). Right Alt with F G H J K are the Amiga dead keys ´ ` ^ ~ ¨: press one, then a letter,
//! for é è ê ñ ü and so on. Keys are taken by position (US layout, like an Amiga keyboard), whatever keyboard
//! layout the desktop uses. Left Alt and Ctrl keep their normal jobs.
//!
//! The table is the Mac version's, which was checked against the "usa" keymap in Kickstart 3.1 (40.068):
//! every key in all four layers and every dead-key combination. Here it's keyed by the hardware keycode GTK
//! reports (Linux evdev code + 8), which is the same on X11 and Wayland.

use unicode_normalization::UnicodeNormalization;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeadKey {
    Acute,
    Grave,
    Circumflex,
    Tilde,
    Diaeresis,
}

impl DeadKey {
    fn combining(self) -> char {
        match self {
            DeadKey::Acute => '\u{0301}',
            DeadKey::Grave => '\u{0300}',
            DeadKey::Circumflex => '\u{0302}',
            DeadKey::Tilde => '\u{0303}',
            DeadKey::Diaeresis => '\u{0308}',
        }
    }

    /// What the dead key gives on its own (followed by Space).
    pub fn spacing(self) -> char {
        match self {
            DeadKey::Acute => '\u{B4}',
            DeadKey::Grave => '`',
            DeadKey::Circumflex => '^',
            DeadKey::Tilde => '~',
            DeadKey::Diaeresis => '\u{A8}',
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AltOutput {
    Char(char),
    Dead(DeadKey),
}

#[derive(Clone, Copy, Debug)]
pub struct KeyEntry {
    pub normal: char,
    pub shifted: char,
    pub alt: Option<AltOutput>,
    pub shift_alt: Option<AltOutput>,
}

const fn e(normal: char, shifted: char) -> KeyEntry {
    KeyEntry { normal, shifted, alt: None, shift_alt: None }
}
const fn c(normal: char, shifted: char, alt: char, shift_alt: char) -> KeyEntry {
    KeyEntry { normal, shifted, alt: Some(AltOutput::Char(alt)), shift_alt: Some(AltOutput::Char(shift_alt)) }
}
const fn d(normal: char, shifted: char, dead: DeadKey) -> KeyEntry {
    KeyEntry { normal, shifted, alt: Some(AltOutput::Dead(dead)), shift_alt: Some(AltOutput::Dead(dead)) }
}

/// The right Alt / AltGr key.
pub const RIGHT_ALT_KEYCODE: u32 = 108;

/// Amiga USA keymap by key position (GTK hardware keycode).
pub fn entry(keycode: u32) -> Option<KeyEntry> {
    Some(match keycode {
        49 => e('`', '~'),
        10 => c('1', '!', '\u{B9}', '!'),
        11 => c('2', '@', '\u{B2}', '@'),
        12 => c('3', '#', '\u{B3}', '#'),
        13 => c('4', '$', '\u{A2}', '$'),
        14 => c('5', '%', '\u{BC}', '%'),
        15 => c('6', '^', '\u{BD}', '^'),
        16 => c('7', '&', '\u{BE}', '&'),
        17 => c('8', '*', '\u{B7}', '*'),
        18 => c('9', '(', '\u{AB}', '('),
        19 => c('0', ')', '\u{BB}', ')'),
        20 => e('-', '_'),
        21 => e('=', '+'),
        51 => e('\\', '|'),
        24 => c('q', 'Q', '\u{E5}', '\u{C5}'),
        25 => c('w', 'W', '\u{B0}', '\u{B0}'),
        26 => c('e', 'E', '\u{A9}', '\u{A9}'),
        27 => c('r', 'R', '\u{AE}', '\u{AE}'),
        28 => c('t', 'T', '\u{FE}', '\u{DE}'),
        29 => c('y', 'Y', '\u{A4}', '\u{A5}'),
        30 => c('u', 'U', '\u{B5}', '\u{B5}'),
        31 => c('i', 'I', '\u{A1}', '\u{A6}'),
        32 => c('o', 'O', '\u{F8}', '\u{D8}'),
        33 => c('p', 'P', '\u{B6}', '\u{B6}'),
        34 => e('[', '{'),
        35 => e(']', '}'),
        38 => c('a', 'A', '\u{E6}', '\u{C6}'),
        39 => c('s', 'S', '\u{DF}', '\u{A7}'),
        40 => c('d', 'D', '\u{F0}', '\u{D0}'),
        41 => d('f', 'F', DeadKey::Acute),
        42 => d('g', 'G', DeadKey::Grave),
        43 => d('h', 'H', DeadKey::Circumflex),
        44 => d('j', 'J', DeadKey::Tilde),
        45 => d('k', 'K', DeadKey::Diaeresis),
        46 => c('l', 'L', '\u{A3}', '\u{A3}'),
        47 => e(';', ':'),
        48 => e('\'', '"'),
        52 => c('z', 'Z', '\u{B1}', '\u{AC}'),
        53 => c('x', 'X', '\u{D7}', '\u{F7}'),
        54 => c('c', 'C', '\u{E7}', '\u{C7}'),
        55 => c('v', 'V', '\u{AA}', '\u{AA}'),
        56 => c('b', 'B', '\u{BA}', '\u{BA}'),
        57 => c('n', 'N', '\u{AD}', '\u{AF}'),
        58 => c('m', 'M', '\u{B8}', '\u{BF}'),
        59 => e(',', '<'),
        60 => e('.', '>'),
        61 => e('/', '?'),
        65 => c(' ', ' ', '\u{A0}', '\u{A0}'),
        // The extra key left of Z on ISO (European) keyboards: the Amiga's extra key.
        94 => c('<', '>', '\u{AB}', '\u{BB}'),
        _ => return None,
    })
}

/// Apply an accent to a character, if the result exists in the Amiga character set (ISO-8859-1).
pub fn compose(accent: DeadKey, base: char) -> Option<char> {
    if base == ' ' {
        return Some(accent.spacing());
    }
    let pair: String = [base, accent.combining()].iter().collect();
    let mut composed = pair.nfc();
    let ch = composed.next()?;
    (composed.next().is_none() && (ch as u32) <= 0xFF).then_some(ch)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn layers() {
        let a = entry(38).unwrap();
        assert_eq!(a.alt, Some(AltOutput::Char('æ')));
        assert_eq!(a.shift_alt, Some(AltOutput::Char('Æ')));
        assert_eq!(entry(41).unwrap().alt, Some(AltOutput::Dead(DeadKey::Acute)));
    }

    #[test]
    fn dead_keys() {
        assert_eq!(compose(DeadKey::Acute, 'e'), Some('é'));
        assert_eq!(compose(DeadKey::Tilde, 'n'), Some('ñ'));
        assert_eq!(compose(DeadKey::Diaeresis, 'U'), Some('Ü'));
        assert_eq!(compose(DeadKey::Circumflex, ' '), Some('^'));
        assert_eq!(compose(DeadKey::Tilde, 'x'), None);
    }
}
