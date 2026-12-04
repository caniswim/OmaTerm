//! SDL input routing and Metalterm's VT/kitty/xterm keyboard encoder.
//! Physical identifiers are USB scancodes from SDL_scancode.h.
//! Text commits (including dead keys and IME) use SDL_TEXT_INPUT.

use mt_core::term::kitty;

pub const SPECIAL: u32 = 1 << 30;

#[derive(Debug, Copy, Clone, Eq, PartialEq)]
pub enum Clipboard {
    Copy,
    Paste,
}

pub fn clipboard_shortcut(key: u32, mods: u32, scan: u32) -> Option<Clipboard> {
    let insert = SPECIAL | u32::from(vk::INSERT);
    match (key, mods) {
        (k, 5) if k == u32::from(b'c') => Some(Clipboard::Copy),
        (k, 5) if k == u32::from(b'v') => Some(Clipboard::Paste),
        (k, 4) if k == insert => Some(Clipboard::Copy),
        (k, 1) if k == insert => Some(Clipboard::Paste),
        (k, 0) if k == SPECIAL | 124 || (k == 0 && scan == 124) => Some(Clipboard::Copy),
        (k, 0) if k == SPECIAL | 125 || (k == 0 && scan == 125) => Some(Clipboard::Paste),
        _ => None,
    }
}

/// A configured foot text binding takes precedence over the negotiated key
/// protocol. Only the main Return key matches (KP_Enter is a separate keysym).
pub fn foot_return<'a>(
    mods: u32,
    key: u32,
    shifted_return: Option<&'a [u8]>,
    alt_shifted_return: Option<&'a [u8]>,
) -> Option<&'a [u8]> {
    match (key, mods) {
        (13, 1) => shifted_return,
        (13, 3) => alt_shifted_return,
        _ => None,
    }
}

#[derive(Debug, Copy, Clone, Default)]
pub struct KeyModes {
    pub cursor: bool,
    pub keypad: bool,
    pub newline: bool,
    pub kitty: u8,
    pub modify_other_keys: u8,
}

pub fn encode(
    key: u32,
    modifier_bits: u32,
    scancode: u32,
    shifted: u32,
    modes: KeyModes,
) -> Option<Vec<u8>> {
    if modifier_bits & (8 | 16) != 0 {
        return None;
    } // Compositor shortcuts and AltGr.
    let key_code = u16::try_from(scancode).ok()?;
    let mods = Modifiers {
        shift: modifier_bits & 1 != 0,
        option: modifier_bits & 2 != 0,
        control: modifier_bits & 4 != 0,
    };
    let modified_text = mods.option || mods.control;
    if !modified_text {
        if !is_editing_key(key_code) {
            return None;
        }
        if !modes.keypad
            && key_code != vk::KEYPAD_ENTER
            && application_keypad_final(key_code).is_some()
        {
            return None;
        }
    }
    let base = char::from_u32(key).filter(|c| !c.is_control());
    let effective = char::from_u32(shifted).filter(|c| !c.is_control()).or(base);
    let mut buffer = [0; 4];
    let chars = effective
        .map(|c| &*c.encode_utf8(&mut buffer))
        .unwrap_or("");
    let keyboard = KeyboardContext {
        protocol: KeyboardProtocol {
            kitty_flags: modes.kitty,
            modify_other_keys: modes.modify_other_keys,
        },
        layout_uses_ascii_letters: base.is_some_and(|c| c.is_ascii()),
        unshifted_character: base,
    };
    encode_with_keyboard_layout(
        key_code,
        chars,
        mods,
        modes.cursor,
        modes.keypad,
        modes.newline,
        keyboard,
    )
}

mod vk {
    pub(super) const A: u16 = 4;
    pub(super) const S: u16 = 22;
    pub(super) const D: u16 = 7;
    pub(super) const F: u16 = 9;
    pub(super) const H: u16 = 11;
    pub(super) const G: u16 = 10;
    pub(super) const Z: u16 = 29;
    pub(super) const X: u16 = 27;
    pub(super) const C: u16 = 6;
    pub(super) const V: u16 = 25;
    pub(super) const B: u16 = 5;
    pub(super) const Q: u16 = 20;
    pub(super) const W: u16 = 26;
    pub(super) const E: u16 = 8;
    pub(super) const R: u16 = 21;
    pub(super) const Y: u16 = 28;
    pub(super) const T: u16 = 23;
    pub(super) const DIGIT_1: u16 = 30;
    pub(super) const DIGIT_2: u16 = 31;
    pub(super) const DIGIT_3: u16 = 32;
    pub(super) const DIGIT_4: u16 = 33;
    pub(super) const DIGIT_6: u16 = 35;
    pub(super) const DIGIT_5: u16 = 34;
    pub(super) const EQUAL: u16 = 46;
    pub(super) const DIGIT_9: u16 = 38;
    pub(super) const DIGIT_7: u16 = 36;
    pub(super) const MINUS: u16 = 45;
    pub(super) const DIGIT_8: u16 = 37;
    pub(super) const DIGIT_0: u16 = 39;
    pub(super) const BRACKET_RIGHT: u16 = 48;
    pub(super) const O: u16 = 18;
    pub(super) const U: u16 = 24;
    pub(super) const BRACKET_LEFT: u16 = 47;
    pub(super) const I: u16 = 12;
    pub(super) const P: u16 = 19;
    pub(super) const RETURN: u16 = 40;
    pub(super) const L: u16 = 15;
    pub(super) const J: u16 = 13;
    pub(super) const QUOTE: u16 = 52;
    pub(super) const K: u16 = 14;
    pub(super) const SEMICOLON: u16 = 51;
    pub(super) const BACKSLASH: u16 = 49;
    pub(super) const COMMA: u16 = 54;
    pub(super) const SLASH: u16 = 56;
    pub(super) const N: u16 = 17;
    pub(super) const M: u16 = 16;
    pub(super) const PERIOD: u16 = 55;
    pub(super) const KEYPAD_ENTER: u16 = 88;
    pub(super) const KEYPAD_DECIMAL: u16 = 99;
    pub(super) const KEYPAD_MULTIPLY: u16 = 85;
    pub(super) const KEYPAD_PLUS: u16 = 87;
    pub(super) const KEYPAD_CLEAR: u16 = 83;
    pub(super) const KEYPAD_DIVIDE: u16 = 84;
    pub(super) const KEYPAD_MINUS: u16 = 86;
    pub(super) const KEYPAD_EQUALS: u16 = 103;
    pub(super) const KEYPAD_0: u16 = 98;
    pub(super) const KEYPAD_1: u16 = 89;
    pub(super) const KEYPAD_2: u16 = 90;
    pub(super) const KEYPAD_3: u16 = 91;
    pub(super) const KEYPAD_4: u16 = 92;
    pub(super) const KEYPAD_5: u16 = 93;
    pub(super) const KEYPAD_6: u16 = 94;
    pub(super) const KEYPAD_7: u16 = 95;
    pub(super) const KEYPAD_8: u16 = 96;
    pub(super) const KEYPAD_9: u16 = 97;
    pub(super) const TAB: u16 = 43;
    pub(super) const DELETE: u16 = 42;
    pub(super) const ESCAPE: u16 = 41;
    pub(super) const INSERT: u16 = 73;
    pub(super) const FORWARD_DELETE: u16 = 76;
    pub(super) const HOME: u16 = 74;
    pub(super) const END: u16 = 77;
    pub(super) const PAGE_UP: u16 = 75;
    pub(super) const PAGE_DOWN: u16 = 78;
    pub(super) const LEFT: u16 = 80;
    pub(super) const RIGHT: u16 = 79;
    pub(super) const DOWN: u16 = 81;
    pub(super) const UP: u16 = 82;
    pub(super) const F1: u16 = 58;
    pub(super) const F2: u16 = 59;
    pub(super) const F3: u16 = 60;
    pub(super) const F4: u16 = 61;
    pub(super) const F5: u16 = 62;
    pub(super) const F6: u16 = 63;
    pub(super) const F7: u16 = 64;
    pub(super) const F8: u16 = 65;
    pub(super) const F9: u16 = 66;
    pub(super) const F10: u16 = 67;
    pub(super) const F11: u16 = 68;
    pub(super) const F12: u16 = 69;
    pub(super) const F13: u16 = 104;
    pub(super) const F14: u16 = 105;
    pub(super) const F15: u16 = 106;
    pub(super) const F16: u16 = 107;
    pub(super) const F17: u16 = 108;
    pub(super) const F18: u16 = 109;
    pub(super) const F19: u16 = 110;
    pub(super) const F20: u16 = 111;
    pub(super) const GRAVE: u16 = 53;
}
fn is_editing_key(key_code: u16) -> bool {
    use vk::*;
    matches!(
        key_code,
        RETURN
            | KEYPAD_ENTER
            | KEYPAD_DECIMAL
            | KEYPAD_MULTIPLY
            | KEYPAD_PLUS
            | KEYPAD_CLEAR
            | KEYPAD_DIVIDE
            | KEYPAD_MINUS
            | KEYPAD_EQUALS
            | KEYPAD_0
            | KEYPAD_1
            | KEYPAD_2
            | KEYPAD_3
            | KEYPAD_4
            | KEYPAD_5
            | KEYPAD_6
            | KEYPAD_7
            | KEYPAD_8
            | KEYPAD_9
            | TAB
            | DELETE
            | ESCAPE
            | INSERT
            | FORWARD_DELETE
            | HOME
            | END
            | PAGE_UP
            | PAGE_DOWN
            | LEFT
            | RIGHT
            | DOWN
            | UP
            | F1
            | F2
            | F3
            | F4
            | F5
            | F6
            | F7
            | F8
            | F9
            | F10
            | F11
            | F12
            | F13
            | F14
            | F15
            | F16
            | F17
            | F18
            | F19
            | F20
    )
}
fn shortcut_ascii(key_code: u16, chars: &str) -> Option<char> {
    let mut characters = chars.chars();
    if let (Some(character), None) = (characters.next(), characters.next())
        && character.is_ascii()
    {
        return Some(character.to_ascii_lowercase());
    }

    physical_ansi_ascii(key_code)
}

/// Shortcut identity when the caller knows whether the active layout has ASCII letters.
///
/// This resolves the ambiguity an `NSEvent` cannot: Dvorak punctuation is logical, while
/// an ASCII punctuation scalar produced by a non-Latin layout is still the physical key.
fn shortcut_ascii_for_layout(
    key_code: u16,
    chars: &str,
    layout_uses_ascii_letters: bool,
) -> Option<char> {
    if layout_uses_ascii_letters || physical_ansi_ascii(key_code).is_none() {
        shortcut_ascii(key_code, chars)
    } else {
        physical_ansi_ascii(key_code).or_else(|| shortcut_ascii(key_code, chars))
    }
}

fn physical_ansi_ascii(key_code: u16) -> Option<char> {
    Some(match key_code {
        vk::A => 'a',
        vk::B => 'b',
        vk::C => 'c',
        vk::D => 'd',
        vk::E => 'e',
        vk::F => 'f',
        vk::G => 'g',
        vk::H => 'h',
        vk::I => 'i',
        vk::J => 'j',
        vk::K => 'k',
        vk::L => 'l',
        vk::M => 'm',
        vk::N => 'n',
        vk::O => 'o',
        vk::P => 'p',
        vk::Q => 'q',
        vk::R => 'r',
        vk::S => 's',
        vk::T => 't',
        vk::U => 'u',
        vk::V => 'v',
        vk::W => 'w',
        vk::X => 'x',
        vk::Y => 'y',
        vk::Z => 'z',
        vk::DIGIT_0 => '0',
        vk::DIGIT_1 => '1',
        vk::DIGIT_2 => '2',
        vk::DIGIT_3 => '3',
        vk::DIGIT_4 => '4',
        vk::DIGIT_5 => '5',
        vk::DIGIT_6 => '6',
        vk::DIGIT_7 => '7',
        vk::DIGIT_8 => '8',
        vk::DIGIT_9 => '9',
        vk::EQUAL => '=',
        vk::MINUS => '-',
        vk::BRACKET_LEFT => '[',
        vk::BRACKET_RIGHT => ']',
        vk::BACKSLASH => '\\',
        vk::SEMICOLON => ';',
        vk::QUOTE => '\'',
        vk::COMMA => ',',
        vk::PERIOD => '.',
        vk::SLASH => '/',
        vk::GRAVE => '`',
        _ => return None,
    })
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct KeyboardProtocol {
    /// The kitty flag stack's top level, as `mt_core::term::KeyboardProtocol::kitty_flags`
    /// reports it.
    pub kitty_flags: u8,
    /// xterm's `modifyOtherKeys` level: 0 off, 1 all but the well-known keys, 2 every
    /// modified key.
    pub modify_other_keys: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct KeyboardContext {
    /// Negotiated terminal keyboard protocol state.
    pub protocol: KeyboardProtocol,
    /// Cached AppKit layout classification used only by legacy Control fallback.
    pub layout_uses_ascii_letters: bool,
    /// Layout-produced key with Shift removed, when supplied by AppKit.
    pub unshifted_character: Option<char>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Modifiers {
    pub control: bool,
    pub option: bool,
    pub shift: bool,
}
fn encode_with_keyboard_layout(
    key_code: u16,
    chars: &str,
    mods: Modifiers,
    application_cursor: bool,
    application_keypad: bool,
    newline_mode: bool,
    keyboard: KeyboardContext,
) -> Option<Vec<u8>> {
    if let Some(sequence) = keyboard_protocol_sequence(
        key_code,
        chars,
        mods,
        keyboard.protocol,
        keyboard.unshifted_character,
    ) {
        return Some(sequence);
    }

    if let Some(sequence) = named_key_sequence(
        key_code,
        mods,
        application_cursor,
        application_keypad,
        newline_mode,
    ) {
        return Some(sequence);
    }

    // Ghostty's non-Roman-layout fallback: AppKit reports Cyrillic (or similar) for
    // `Ctrl-C`, but terminal programs universally expect ETX from the physical/logical C
    // key. The layout-aware helper also makes punctuation physical for non-Roman layouts,
    // preventing an ASCII scalar from the wrong key from impersonating `Ctrl-[`/`]`/`/`.
    // Multi-scalar text is left to the existing loop: it is composed text, not one key.
    let mut characters = chars.chars();
    let one_character = characters.next().is_some() && characters.next().is_none();
    if mods.control
        && !mods.shift
        && (chars.is_empty() || one_character)
        && let Some(character) =
            shortcut_ascii_for_layout(key_code, chars, keyboard.layout_uses_ascii_letters)
    {
        let mut out = Vec::with_capacity(1 + usize::from(mods.option));
        if mods.option {
            out.push(0x1b);
        }
        if let Some(control) = control_byte(character) {
            out.push(control);
        } else {
            let mut buf = [0u8; 4];
            out.extend_from_slice(character.encode_utf8(&mut buf).as_bytes());
        }
        return Some(out);
    }

    let mut out = Vec::new();
    for ch in chars.chars() {
        if mods.control
            && let Some(c) = control_byte(ch)
        {
            if mods.option {
                out.push(0x1b);
            }
            out.push(c);
            continue;
        }
        if mods.option {
            // Meta as ESC-prefix, which is what shells expect for Alt-b / Alt-f.
            out.push(0x1b);
        }
        let mut buf = [0u8; 4];
        out.extend_from_slice(ch.encode_utf8(&mut buf).as_bytes());
    }

    (!out.is_empty()).then_some(out)
}

/// The bytes one of the two keyboard protocols asks for, or `None` to encode this key the
/// way every program that never asked has always seen it.
fn keyboard_protocol_sequence(
    key_code: u16,
    chars: &str,
    mods: Modifiers,
    keyboard: KeyboardProtocol,
    unshifted_character: Option<char>,
) -> Option<Vec<u8>> {
    if keyboard.kitty_flags != 0 {
        kitty_sequence(
            key_code,
            chars,
            mods,
            keyboard.kitty_flags,
            unshifted_character,
        )
    } else if keyboard.modify_other_keys != 0 {
        modify_other_keys_sequence(key_code, chars, mods, keyboard.modify_other_keys)
    } else {
        None
    }
}

/// The CSI-u codepoint of the four keys whose legacy encoding is a bare control byte, and
/// which are therefore the ones the protocol exists to disambiguate.
fn kitty_control_key(key_code: u16) -> Option<u32> {
    Some(match key_code {
        vk::ESCAPE => 27,
        vk::RETURN | vk::KEYPAD_ENTER => 13,
        vk::TAB => 9,
        vk::DELETE => 127,
        _ => return None,
    })
}

/// One key under the kitty keyboard protocol.
///
/// `None` means "the legacy bytes are already right", and that is the common answer: the
/// protocol's own rule is that a key which already has an unambiguous encoding keeps it
/// unless `REPORT_ALL_AS_ESCAPE` says otherwise. So a program that turns on
/// `DISAMBIGUATE` alone still sees `\r`, `\t`, `\x1b[A` and plain text exactly as it does
/// today, and only the ambiguous cases move.
fn kitty_sequence(
    key_code: u16,
    chars: &str,
    mods: Modifiers,
    flags: u8,
    unshifted_character: Option<char>,
) -> Option<Vec<u8>> {
    let report_all = flags & kitty::REPORT_ALL_AS_ESCAPE != 0;
    let disambiguate = flags & kitty::DISAMBIGUATE != 0;
    let modified = xterm_modifier(mods);
    let modifier = modified.unwrap_or(1);

    if let Some(codepoint) = kitty_control_key(key_code) {
        // Escape is the one key that moves even unmodified: telling `ESC` apart from the
        // first byte of a sequence is the entire point of `DISAMBIGUATE`, and wezterm
        // says so in the same words at `wezterm-input-types/src/lib.rs:1727-1731`.
        let always = report_all || (disambiguate && key_code == vk::ESCAPE);
        if always || modified.is_some() {
            return Some(csi_u(codepoint, modifier, None));
        }
        return None;
    }

    if is_editing_key(key_code) {
        // Named keys already encode unambiguously and keep their bytes — including the
        // modified forms `csi_key` builds. The exception is this terminal's own Option
        // word-motion overrides: `⌥←` sends `ESC b` for the shell's benefit, and a
        // program that asked for the true key event is entitled to the true key event.
        if option_only(mods) {
            return match key_code {
                vk::LEFT => Some(b"\x1b[1;3D".to_vec()),
                vk::RIGHT => Some(b"\x1b[1;3C".to_vec()),
                vk::FORWARD_DELETE => Some(b"\x1b[3;3~".to_vec()),
                _ => None,
            };
        }
        return None;
    }

    // A text key. AppKit supplies the actual unshifted layout character for shifted
    // events; callers without a native event retain the historical US-table fallback.
    let mut characters = chars.chars();
    let character = characters.next()?;
    if characters.next().is_some() {
        // A composed sequence from an input method is not a key event and has no
        // codepoint to report; it goes through as the text it is.
        return None;
    }
    if !(report_all || (disambiguate && (mods.control || mods.option))) {
        return None;
    }
    let text = (flags & kitty::REPORT_ASSOCIATED_TEXT != 0).then_some(character);
    let unshifted = unshifted_character.unwrap_or_else(|| {
        if mods.shift || flags & kitty::REPORT_ALTERNATE_KEYS == 0 || character.is_alphabetic() {
            us_layout_unshift(character)
        } else {
            // Non-US layouts can put +, &, etc. directly on an unshifted key.
            character
        }
    });
    if flags & kitty::REPORT_ALTERNATE_KEYS == 0 || unshifted.is_control() {
        return Some(csi_u(unshifted as u32, modifier, text));
    }
    let shifted = (mods.shift && character != unshifted).then_some(character);
    // Ghostty omits redundant base identities, including a base already reported as
    // the shifted character. The base comes from the physical PC/ANSI key, never from
    // shortcut_ascii(), which deliberately prefers the active Latin layout.
    let base =
        physical_ansi_ascii(key_code).filter(|base| *base != unshifted && *base != character);
    if shifted.is_none() && base.is_none() {
        return Some(csi_u(unshifted as u32, modifier, text));
    }
    use std::fmt::Write;
    let mut sequence = String::with_capacity(48);
    write!(sequence, "\x1b[{}", unshifted as u32).unwrap();
    if let Some(shifted) = shifted {
        write!(sequence, ":{}", shifted as u32).unwrap();
    }
    if let Some(base) = base {
        if shifted.is_none() {
            sequence.push(':');
        }
        write!(sequence, ":{}", base as u32).unwrap();
    }
    write!(sequence, ";{modifier}").unwrap();
    if let Some(text) = text {
        write!(sequence, ";{}", text as u32).unwrap();
    }
    sequence.push('u');
    Some(sequence.into_bytes())
}

/// `CSI unicode-key ; modifiers [; text] u` — the protocol's one general form.
fn csi_u(codepoint: u32, modifier: u8, text: Option<char>) -> Vec<u8> {
    match text {
        Some(character) => {
            format!("\x1b[{codepoint};{modifier};{}u", character as u32).into_bytes()
        }
        None => format!("\x1b[{codepoint};{modifier}u").into_bytes(),
    }
}

/// One key under xterm's `modifyOtherKeys`, which is the same question kitty's
/// `DISAMBIGUATE` asks and a different answer on the wire: `CSI 27 ; modifiers ;
/// codepoint ~` rather than `CSI codepoint ; modifiers u`. One decision point, two
/// emitters — which is exactly wezterm's shape, where both come out of `csi_u_encode`
/// (`termwiz/src/input.rs:585-618`).
///
/// Level 1 leaves the well-known control keys alone and level 2 does not
/// (`termwiz/src/input.rs:597-605`), which is the whole difference between the two: a
/// program at level 1 still gets `0x03` for `Ctrl-C`, and one at level 2 has said it can
/// take `CSI 27 ; 5 ; 99 ~` for it.
fn modify_other_keys_sequence(
    key_code: u16,
    chars: &str,
    mods: Modifiers,
    level: u8,
) -> Option<Vec<u8>> {
    // Named keys keep their own encodings: the resource is `modifyOtherKeys`, and a
    // cursor key is not an other key — xterm gives those `modifyCursorKeys`, which this
    // terminal does not vary.
    if is_editing_key(key_code) || !mods.control {
        return None;
    }
    let mut characters = chars.chars();
    let character = characters.next()?;
    if characters.next().is_some() {
        return None;
    }
    if level < 2 && !mods.shift && matches!(shortcut_ascii(key_code, chars), Some('c' | 'd')) {
        return None;
    }
    let modifier = xterm_modifier(mods)?;
    Some(format!("\x1b[27;{modifier};{}~", character as u32).into_bytes())
}

/// The unshifted key behind a shifted glyph, on a US layout.
///
/// The protocol reports the key, not the glyph: `ctrl+shift+a` is key `a` with two
/// modifiers, not key `A`. macOS hands this encoder `charactersIgnoringModifiers`, which
/// already drops Control and Option but keeps Shift, so this is the one step left. The
/// table is wezterm's (`wezterm-input-types/src/lib.rs:2199-2229`) and the fallback is
/// the same: a character with no single-char lowercase — every non-Latin layout — is its
/// own key.
fn us_layout_unshift(character: char) -> char {
    match character {
        '!' => '1',
        '@' => '2',
        '#' => '3',
        '$' => '4',
        '%' => '5',
        '^' => '6',
        '&' => '7',
        '*' => '8',
        '(' => '9',
        ')' => '0',
        '_' => '-',
        '+' => '=',
        '~' => '`',
        '{' => '[',
        '}' => ']',
        '|' => '\\',
        ':' => ';',
        '"' => '\'',
        '<' => ',',
        '>' => '.',
        '?' => '/',
        other => {
            let mut lowered = other.to_lowercase();
            match (lowered.next(), lowered.next()) {
                (Some(single), None) => single,
                _ => other,
            }
        }
    }
}

fn named_key_sequence(
    key_code: u16,
    mods: Modifiers,
    application_cursor: bool,
    application_keypad: bool,
    newline_mode: bool,
) -> Option<Vec<u8>> {
    if application_keypad
        && xterm_modifier(mods).is_none()
        && let Some(final_byte) = application_keypad_final(key_code)
    {
        return Some(vec![0x1b, b'O', final_byte]);
    }
    let sequence = match key_code {
        vk::UP => cursor_key(b'A', mods, application_cursor),
        vk::DOWN => cursor_key(b'B', mods, application_cursor),
        vk::RIGHT if option_only(mods) => b"\x1bf".to_vec(),
        vk::RIGHT => cursor_key(b'C', mods, application_cursor),
        vk::LEFT if option_only(mods) => b"\x1bb".to_vec(),
        vk::LEFT => cursor_key(b'D', mods, application_cursor),
        vk::HOME => cursor_key(b'H', mods, application_cursor),
        vk::END => cursor_key(b'F', mods, application_cursor),
        vk::PAGE_UP => tilde_key(5, mods),
        vk::PAGE_DOWN => tilde_key(6, mods),
        vk::INSERT => tilde_key(2, mods),
        vk::FORWARD_DELETE if option_only(mods) => b"\x1bd".to_vec(),
        vk::FORWARD_DELETE => tilde_key(3, mods),
        vk::DELETE => backspace_key(mods),
        vk::RETURN | vk::KEYPAD_ENTER => {
            meta_prefix(if newline_mode { b"\r\n" } else { b"\r" }, mods.option)
        }
        vk::TAB if mods.shift && (mods.option || mods.control) => {
            csi_key(1, b'Z', mods).expect("modified tab has a modifier")
        }
        vk::TAB if mods.shift => b"\x1b[Z".to_vec(),
        vk::TAB => meta_prefix(b"\t", mods.option),
        vk::ESCAPE => meta_prefix(b"\x1b", mods.option),
        vk::F1 => function_key(b'P', mods),
        vk::F2 => function_key(b'Q', mods),
        vk::F3 => function_key(b'R', mods),
        vk::F4 => function_key(b'S', mods),
        vk::F5 => tilde_key(15, mods),
        vk::F6 => tilde_key(17, mods),
        vk::F7 => tilde_key(18, mods),
        vk::F8 => tilde_key(19, mods),
        vk::F9 => tilde_key(20, mods),
        vk::F10 => tilde_key(21, mods),
        vk::F11 => tilde_key(23, mods),
        vk::F12 => tilde_key(24, mods),
        vk::F13 => tilde_key(25, mods),
        vk::F14 => tilde_key(26, mods),
        vk::F15 => tilde_key(28, mods),
        vk::F16 => tilde_key(29, mods),
        vk::F17 => tilde_key(31, mods),
        vk::F18 => tilde_key(32, mods),
        vk::F19 => tilde_key(33, mods),
        vk::F20 => tilde_key(34, mods),
        _ => return None,
    };
    Some(sequence)
}

fn application_keypad_final(key_code: u16) -> Option<u8> {
    Some(match key_code {
        vk::KEYPAD_0 => b'p',
        vk::KEYPAD_1 => b'q',
        vk::KEYPAD_2 => b'r',
        vk::KEYPAD_3 => b's',
        vk::KEYPAD_4 => b't',
        vk::KEYPAD_5 => b'u',
        vk::KEYPAD_6 => b'v',
        vk::KEYPAD_7 => b'w',
        vk::KEYPAD_8 => b'x',
        vk::KEYPAD_9 => b'y',
        vk::KEYPAD_DECIMAL => b'n',
        vk::KEYPAD_MULTIPLY => b'j',
        vk::KEYPAD_PLUS => b'k',
        vk::KEYPAD_CLEAR => b'l',
        vk::KEYPAD_DIVIDE => b'o',
        vk::KEYPAD_MINUS => b'm',
        vk::KEYPAD_EQUALS => b'X',
        vk::KEYPAD_ENTER => b'M',
        _ => return None,
    })
}

fn option_only(mods: Modifiers) -> bool {
    mods.option && !mods.shift && !mods.control
}

fn backspace_key(mods: Modifiers) -> Vec<u8> {
    if mods.option {
        // ZLE/readline accept both Meta-DEL and Meta-Control-H for word deletion.
        meta_prefix(if mods.control { b"\x08" } else { b"\x7f" }, true)
    } else if mods.control {
        // Apple Terminal documents Control-H as backward delete.
        vec![0x08]
    } else {
        // DEL, not BS: this is what `stty erase` defaults to on macOS.
        vec![0x7f]
    }
}

fn cursor_key(final_byte: u8, mods: Modifiers, application_cursor: bool) -> Vec<u8> {
    if let Some(sequence) = csi_key(1, final_byte, mods) {
        sequence
    } else if application_cursor {
        vec![0x1b, b'O', final_byte]
    } else {
        vec![0x1b, b'[', final_byte]
    }
}

fn function_key(final_byte: u8, mods: Modifiers) -> Vec<u8> {
    csi_key(1, final_byte, mods).unwrap_or_else(|| vec![0x1b, b'O', final_byte])
}

fn tilde_key(parameter: u8, mods: Modifiers) -> Vec<u8> {
    csi_key(parameter, b'~', mods).unwrap_or_else(|| {
        let mut sequence = format!("\x1b[{parameter}").into_bytes();
        sequence.push(b'~');
        sequence
    })
}

fn csi_key(parameter: u8, final_byte: u8, mods: Modifiers) -> Option<Vec<u8>> {
    let modifier = xterm_modifier(mods)?;
    let mut sequence = format!("\x1b[{parameter};{modifier}").into_bytes();
    sequence.push(final_byte);
    Some(sequence)
}

/// Xterm's modifier parameter: 1 + Shift + 2*Alt + 4*Control.
fn xterm_modifier(mods: Modifiers) -> Option<u8> {
    let bits = u8::from(mods.shift) + 2 * u8::from(mods.option) + 4 * u8::from(mods.control);
    (bits != 0).then_some(bits + 1)
}

fn meta_prefix(bytes: &[u8], meta: bool) -> Vec<u8> {
    let mut sequence = Vec::with_capacity(bytes.len() + usize::from(meta));
    if meta {
        sequence.push(0x1b);
    }
    sequence.extend_from_slice(bytes);
    sequence
}

/// The C0 code for a Control combination, if there is one.
fn control_byte(ch: char) -> Option<u8> {
    match ch {
        'a'..='z' => Some(ch as u8 - b'a' + 1),
        'A'..='Z' => Some(ch as u8 - b'A' + 1),
        '@' | ' ' | '2' => Some(0x00),
        '[' | '{' | '3' => Some(0x1b),
        '\\' | '|' | '4' => Some(0x1c),
        ']' | '}' | '5' => Some(0x1d),
        '^' | '~' | '6' => Some(0x1e),
        '_' | '/' | '7' => Some(0x1f),
        '?' | '8' => Some(0x7f),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn foot_bindings_match_modifiers_exactly_and_keep_the_protocol_fallback() {
        let insert = SPECIAL | 73;
        for (k, mods, scan, expected) in [
            (insert, 4, 73, Some(Clipboard::Copy)),
            (insert, 1, 73, Some(Clipboard::Paste)),
            (b'c'.into(), 5, 6, Some(Clipboard::Copy)),
            (b'v'.into(), 5, 25, Some(Clipboard::Paste)),
            (SPECIAL | 124, 0, 124, Some(Clipboard::Copy)),
            (0, 0, 125, Some(Clipboard::Paste)),
            (SPECIAL | 125, 0, 125, Some(Clipboard::Paste)),
            (0, 0, 124, Some(Clipboard::Copy)),
            (SPECIAL | 124, 4, 124, None),
            (insert, 3, 73, None),
        ] {
            assert_eq!(clipboard_shortcut(k, mods, scan), expected);
        }
        for (key, mods) in [(13, 0), (13, 5), (SPECIAL | 88, 1)] {
            assert_eq!(foot_return(mods, key, Some(b"alpha"), Some(b"beta")), None);
        }
        assert_eq!(foot_return(1, 13, None, None), None);
        assert_eq!(
            foot_return(1, 13, Some(b"alpha"), None),
            Some(&b"alpha"[..])
        );
        assert_eq!(foot_return(3, 13, None, Some(b"beta")), Some(&b"beta"[..]));
    }

    #[test]
    fn negotiated_keys_and_legacy_bytes() {
        let mut modes = KeyModes::default();
        assert_eq!(encode(13, 1, 40, 13, modes).unwrap(), b"\r");
        assert_eq!(encode('i' as u32, 4, 12, 'i' as u32, modes).unwrap(), b"\t");
        modes.kitty = kitty::DISAMBIGUATE;
        assert_eq!(encode(13, 1, 40, 13, modes).unwrap(), b"\x1b[13;2u");
        assert_eq!(
            encode('i' as u32, 4, 12, 'i' as u32, modes).unwrap(),
            b"\x1b[105;5u"
        );
        assert_eq!(encode(27, 0, 41, 27, modes).unwrap(), b"\x1b[27;1u");
        modes.kitty = 0;
        modes.modify_other_keys = 2;
        assert_eq!(
            encode('c' as u32, 4, 6, 'c' as u32, modes).unwrap(),
            b"\x1b[27;5;99~"
        );
        modes.cursor = true;
        assert_eq!(encode(SPECIAL | 82, 0, 82, 0, modes).unwrap(), b"\x1bOA");
        modes.keypad = true;
        assert_eq!(encode(SPECIAL | 89, 0, 89, 0, modes).unwrap(), b"\x1bOq");
    }

    #[test]
    fn zoom_shortcuts_follow_layout_and_leave_other_modifiers_to_the_pty() {
        let zoom =
            |base: char, shifted: char, mods: u32| font_zoom(base.into(), shifted.into(), mods);
        assert_eq!(zoom('=', '=', 4), Some(1));
        assert_eq!(zoom('=', '+', 5), Some(1));
        assert_eq!(zoom('+', '+', 4), Some(1));
        assert_eq!(zoom('-', '-', 4), Some(-1));
        assert_eq!(zoom('0', '0', 4), Some(0));
        assert_eq!(zoom('à', '0', 5), Some(0));
        assert_eq!(zoom('-', '_', 5), None);
        assert_eq!(zoom('0', ')', 5), None);
        for (key, expected) in [
            (vk::KEYPAD_PLUS, 1),
            (vk::KEYPAD_MINUS, -1),
            (vk::KEYPAD_0, 0),
        ] {
            let code = SPECIAL | u32::from(key);
            assert_eq!(font_zoom(code, code, 4), Some(expected));
            assert_eq!(font_zoom(code, code, 5), None);
        }
        for mods in [0, 1, 2, 4 | 2, 4 | 8, 4 | 16] {
            assert_eq!(zoom('=', '=', mods), None);
        }
    }

    #[test]
    fn sdl_text_owns_plain_compose_and_altgr_input() {
        let modes = KeyModes {
            kitty: 21,
            ..Default::default()
        };
        assert!(encode('a' as u32, 0, 4, 'a' as u32, modes).is_none());
        assert!(encode('e' as u32, 16 | 2, 8, '€' as u32, modes).is_none());
        assert!(encode('e' as u32, 1, 8, 'E' as u32, modes).is_none());
        assert!(encode('e' as u32, 8, 8, 'e' as u32, modes).is_none());
    }
}

/// Keep the PTY queue's all-or-nothing contract for the whole paste.
pub fn paste(bytes: &[u8], bracketed: bool) -> Vec<u8> {
    let text = String::from_utf8_lossy(bytes);
    if bracketed {
        let mut out = Vec::with_capacity(bytes.len() + 12);
        out.extend_from_slice(b"\x1b[200~");
        out.extend(text.bytes().filter(|&b| b != 0x1b && b != 0));
        out.extend_from_slice(b"\x1b[201~");
        out
    } else {
        text.replace("\r\n", "\r").replace('\n', "\r").into_bytes()
    }
}

/// Resolve foot's logical zoom bindings. Shift can be consumed by the layout
/// (e.g. US Shift+= for "+" or French Shift+à for "0"). Additional modifiers
/// and explicit Ctrl+Shift+keypad shortcuts still belong to applications.
pub fn font_zoom(key: u32, shifted: u32, mods: u32) -> Option<i8> {
    const CTRL: u32 = 4;
    const CTRL_SHIFT: u32 = 5;
    if mods == CTRL {
        match key {
            k if k == SPECIAL | u32::from(vk::KEYPAD_PLUS) => return Some(1),
            k if k == SPECIAL | u32::from(vk::KEYPAD_MINUS) => return Some(-1),
            k if k == SPECIAL | u32::from(vk::KEYPAD_0) => return Some(0),
            _ => {}
        }
    } else if mods != CTRL_SHIFT {
        return None;
    }
    let symbol = match mods {
        CTRL_SHIFT if key != shifted => shifted,
        CTRL_SHIFT => return None,
        _ => key,
    };
    match char::from_u32(symbol)? {
        '+' | '=' => Some(1),
        '-' => Some(-1),
        '0' => Some(0),
        _ => None,
    }
}
