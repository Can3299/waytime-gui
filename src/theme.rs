//! Light/dark themes driven by the system window appearance.

use gpui::{Rgba, WindowAppearance, rgb};

/// Return `color` with its alpha channel replaced (`Rgba` has no `.opacity()`).
pub fn with_alpha(mut color: Rgba, alpha: f32) -> Rgba {
    color.a = alpha.clamp(0.0, 1.0);
    color
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub dark: bool,
    pub bg: Rgba,
    pub surface: Rgba,
    pub surface_alt: Rgba,
    pub border: Rgba,
    pub text: Rgba,
    pub text_muted: Rgba,
    pub accent: Rgba,
    pub accent_text: Rgba,
    pub danger: Rgba,
    pub grid: Rgba,
}

impl Theme {
    pub fn for_appearance(appearance: WindowAppearance) -> Self {
        let dark = matches!(
            appearance,
            WindowAppearance::Dark | WindowAppearance::VibrantDark
        );
        Self::from_dark(dark)
    }

    pub fn from_dark(dark: bool) -> Self {
        if dark {
            Self {
                dark,
                bg: rgb(0x11141a),
                surface: rgb(0x161b23),
                surface_alt: rgb(0x1b222d),
                border: rgb(0x262f3d),
                text: rgb(0xf2f5f9),
                text_muted: rgb(0x9aa7b8),
                accent: rgb(0x4f8cff),
                accent_text: rgb(0xffffff),
                danger: rgb(0xff7a6b),
                grid: rgb(0x232b38),
            }
        } else {
            Self {
                dark,
                bg: rgb(0xf4f6fa),
                surface: rgb(0xfcfdfe),
                surface_alt: rgb(0xf1f3f6),
                border: rgb(0xe4e8ef),
                text: rgb(0x14181f),
                text_muted: rgb(0x5c6675),
                accent: rgb(0x2563eb),
                accent_text: rgb(0xffffff),
                danger: rgb(0xd92d20),
                grid: rgb(0xebeff4),
            }
        }
    }
}
