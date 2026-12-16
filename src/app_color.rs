//! Stable per-application colors.
//!
//! The color is derived from a hash of the (lowercased) `app_id`, never from
//! rank, so an application keeps its color across periods, buckets, restarts,
//! and changes in its usage share.

use gpui::{Rgba, rgb};

/// Vibrant 16-color palette tuned for light backgrounds.
const PALETTE_LIGHT: [u32; 16] = [
    0xe53935, 0xd81b60, 0x8e24aa, 0x5e35b1, 0x3949ab, 0x1e88e5, 0x039be5, 0x00acc1, 0x00897b,
    0x43a047, 0x7cb342, 0xc0ca33, 0xfdd835, 0xfb8c00, 0xf4511e, 0x6d4c41,
];

/// Same hues, lightened for dark backgrounds.
const PALETTE_DARK: [u32; 16] = [
    0xff6b60, 0xf06292, 0xba68c8, 0x9575cd, 0x7986cb, 0x64b5f6, 0x4fc3f7, 0x4dd0e1, 0x4db6ac,
    0x81c784, 0xaed581, 0xdce775, 0xfff176, 0xffb74d, 0xff8a65, 0xbcaaa4,
];

/// FNV-1a 64-bit over the lowercased app id — deterministic across runs/platforms.
pub fn app_hash(app_id: &str) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in app_id.to_lowercase().bytes() {
        hash ^= byte as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

pub fn palette_index(app_id: &str) -> usize {
    (app_hash(app_id) % PALETTE_LIGHT.len() as u64) as usize
}

pub fn color_for(app_id: &str, dark: bool) -> Rgba {
    let index = palette_index(app_id);
    rgb(if dark {
        PALETTE_DARK[index]
    } else {
        PALETTE_LIGHT[index]
    })
}

/// Color used for the aggregated "Other" chart segment.
pub fn other_color(dark: bool) -> Rgba {
    rgb(if dark { 0x8a94a6 } else { 0x9aa3b2 })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn color_is_stable_and_case_insensitive() {
        assert_eq!(palette_index("firefox"), palette_index("firefox"));
        assert_eq!(palette_index("Firefox"), palette_index("FIREFOX"));
        assert_eq!(color_for("code", false), color_for("CODE", false));
        assert_ne!(color_for("code", false), color_for("code", true));
    }

    #[test]
    fn palette_covers_sample_apps_well() {
        let apps = [
            "firefox",
            "code",
            "nvim",
            "kitty",
            "discord",
            "steam",
            "gimp",
            "vlc",
            "obsidian",
            "chromium",
            "telegram",
            "spotify",
            "libreoffice",
            "kate",
            "dolphin",
            "konsole",
            "alacritty",
            "wezterm",
            "thunderbird",
            "anki",
        ];
        let distinct: HashSet<usize> = apps.iter().map(|a| palette_index(a)).collect();
        // 20 real-world ids should spread over most of the palette (some
        // collisions are expected with a 16-color palette).
        assert!(
            distinct.len() >= 12,
            "expected >=12 distinct colors, got {}",
            distinct.len()
        );
    }
}
