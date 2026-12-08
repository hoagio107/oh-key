//! The look as plain colours, copied from oh-snap: a terminal's mono type in a warm
//! palette, ivory on warm ink with a clay-orange accent.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rgba {
    pub red: f32,
    pub green: f32,
    pub blue: f32,
    pub alpha: f32,
}

pub const fn rgb(red: u8, green: u8, blue: u8, alpha: f32) -> Rgba {
    Rgba {
        red: red as f32 / 255.0,
        green: green as f32 / 255.0,
        blue: blue as f32 / 255.0,
        alpha,
    }
}

pub const INK: Rgba = rgb(0x14, 0x17, 0x1C, 1.0);
/// Cards sit on this, one step lighter than the window.
pub const INK_PANEL: Rgba = rgb(0x1C, 0x20, 0x28, 1.0);
/// Buttons and popup lists that stand out from a card.
pub const RAISED: Rgba = rgb(0x24, 0x29, 0x34, 1.0);
/// Outlines of controls; never a divider line.
pub const RULE: Rgba = rgb(0x32, 0x38, 0x46, 1.0);
pub const TEXT: Rgba = rgb(0xF3, 0xF5, 0xF8, 1.0);
pub const TEXT_DIM: Rgba = rgb(0x9A, 0xA3, 0xB2, 1.0);
pub const HOVER: Rgba = rgb(0xF3, 0xF5, 0xF8, 0.08);
pub const ACCENT: Rgba = rgb(0x4F, 0x8F, 0xF7, 1.0);
pub const ACCENT_SOFT: Rgba = rgb(0x4F, 0x8F, 0xF7, 0.18);

/// Windows DWM caption COLORREF (`0x00BBGGRR`) matching `INK`.
pub const CAPTION_COLORREF: u32 = 0x001C_1714;
