//! The colours to choose from. Everything else on screen follows from a background and an accent.
pub type Rgb = [u8; 3];

/// Ready-made pairs of background and accent.
pub const THEMES: [(&str, Rgb, Rgb); 9] = [
    ("Graphite", [0x14, 0x16, 0x1A], [0xFF, 0xC2, 0x4A]),
    ("Midnight", [0x0E, 0x16, 0x26], [0x7C, 0xC4, 0xFF]),
    ("Spruce", [0x0A, 0x16, 0x18], [0x5E, 0xDF, 0xC2]),
    ("Black", [0x00, 0x00, 0x00], [0xF5, 0xF5, 0xF4]),
    ("Plum", [0x1C, 0x14, 0x24], [0xFF, 0x8F, 0xB8]),
    ("Paper", [0xF4, 0xF4, 0xF1], [0xA8, 0x4E, 0x0C]),
    // For eyes that need more: pairs that are told apart by how light they are, and not by their colour alone.
    ("Black and yellow", [0x00, 0x00, 0x00], [0xFF, 0xE1, 0x00]),
    ("Navy and yellow", [0x00, 0x16, 0x40], [0xFF, 0xD8, 0x3D]),
    ("White and blue", [0xFF, 0xFF, 0xFF], [0x00, 0x3D, 0xA5]),
];
pub const ACCENTS: [Rgb; 8] = [[0xFF, 0xC2, 0x4A], [0x5E, 0xDF, 0xC2], [0x7C, 0xC4, 0xFF], [0xFF, 0x8A, 0x73], [0xFF, 0x8F, 0xB8], [0xB9, 0xA2, 0xFF], [0xB7, 0xE0, 0x5C], [0xF5, 0xF5, 0xF4]];

/// How clearly grey texts, lines and frames stand out, with any background.
pub const CONTRASTS: [&str; 3] = ["Normal", "Clearer", "Strongest"];

/// Every colour on screen.
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Colours {
    pub bg: Rgb,
    pub panel: Rgb,
    pub raised: Rgb,
    pub line: Rgb,
    pub text: Rgb,
    pub muted: Rgb,
    pub accent: Rgb,
    /// The accent where it stands for itself, as a line or in text.
    pub accent_line: Rgb,
    /// On top of the accent.
    pub ink: Rgb,
    /// Errors, warnings and the mark of a live channel.
    pub alert: Rgb,
    /// Less important texts on the dark bars over the picture.
    pub soft: Rgb,
    pub dark: bool,
}

fn light(c: Rgb) -> f32 {
    let part = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
    };
    0.2126 * part(c[0]) + 0.7152 * part(c[1]) + 0.0722 * part(c[2])
}

/// From 1, the same, to 21, black on white. Text needs 4.5.
pub fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (a, b) = (light(a), light(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

pub fn mix(a: Rgb, b: Rgb, part: f32) -> Rgb {
    std::array::from_fn(|n| (a[n] as f32 + (b[n] as f32 - a[n] as f32) * part).round() as u8)
}

impl Colours {
    /// `contrast` is one of `CONTRASTS`.
    pub fn new(bg: Rgb, accent: Rgb, contrast_wanted: u8) -> Self {
        // For grey text: how near to the other text, and the least it needs. Then the same for lines and frames.
        let (grey, least, edge, least_edge) = match contrast_wanted {
            0 => (0.55, 4.5, 0.16, 1.0),
            1 => (0.74, 7.0, 0.3, 1.8),
            _ => (0.9, 10.0, 0.5, 3.0),
        };
        let (black, white) = ([0; 3], [255; 3]);
        let dark = contrast(white, bg) >= contrast(black, bg);
        let (top, other) = if dark { (white, black) } else { (black, white) };
        // Surfaces step towards the text, unless that would leave too little contrast for it.
        let step = if contrast(top, mix(bg, top, 0.09)) >= 6.0 { top } else { other };
        let (panel, raised) = (mix(bg, step, 0.035), mix(bg, step, 0.09));
        let readable = |c: Rgb, least: f32| {
            let fits = |c: Rgb| [bg, panel, raised].iter().all(|s| contrast(c, *s) >= least);
            (0..=20).map(|n| mix(c, top, n as f32 / 20.0)).find(|c| fits(*c)).unwrap_or(top)
        };
        Colours {
            bg, panel, raised, accent, dark,
            line: readable(mix(bg, top, edge), least_edge),
            text: if contrast_wanted > 1 { top } else { readable(mix(top, bg, 0.05), 7.0) },
            muted: readable(mix(bg, top, grey), least),
            accent_line: readable(accent, least.min(7.0)),
            soft: [[0x9A, 0x9B, 0xA0], [0xC8, 0xC9, 0xCB], [0xFF; 3]][contrast_wanted.min(2) as usize],
            ink: if contrast(black, accent) >= contrast(white, accent) { black } else { white },
            alert: readable([0xFF, 0x7A, 0x5C], least.min(7.0)),
        }
    }

    /// The accent on the dark bars over the picture, which are the same with every background.
    pub fn on_picture(&self) -> Rgb {
        Self::new([0x11, 0x11, 0x13], self.accent, 0).accent_line
    }
}
