//! The Authentic shader: each console's unlit, reflective LCD as it looks in room light. The
//! reflector behind the liquid crystal is the brightest the picture gets; a pixel only takes
//! light away from it.
//!
//! Sources:
//! - Game Boy and Pocket: Harlequin's gameboy shader in its dmg-3x and gb-pocket-3x presets
//!   (libretro glsl-shaders, handheld/console-border), settings, palettes, shadow and glass
//!   reflection alike. Each dot is a share of ink over the lit panel; the gaps between dots
//!   take some of their neighbours' ink; the dots cast a soft shadow on the reflector. Its
//!   shades are TWB64's "DMG Ver." and PixelShift's "GB Old" and "GB Pocket" palettes, and,
//!   as BGB's "reality" colours do, its middle shades turn blue-green.
//! - Game Boy Light: TWB64's "Light Ver." lightest and darkest shades, on the Pocket's
//!   panel and settings; nobody has measured the Light.
//! - Ghosting: blended in shades of grey before the colours are applied, as BGB's "DMG
//!   reality" frame blend does (bgb.bircd.org/reality), so a flickered shade between black
//!   and white shows the LCD's own middle shade.
//! - GBC: BGB's "GBC reality" colours at their true, dark reflective brightness, made from
//!   photographs of an 8x8x8 cube of colours under calibrated light. Its white, its black
//!   and the 2,560 colours of its test screen fit Pokefan531's measured ramp, raised to a
//!   power for each channel, and a matrix to within about 5 levels of 255.
//! - GBA colour response: Pokefan531's 2026 spectrophotometer measurements
//!   (github.com/Pokefan531/Handheld-Colorspace-Shaders), per-code ramps and matrices.
//! - GBA panel white tint: the Handheld Color Space Project's reflectance readings. Drawn
//!   at the GBC's brightness and contrast, since the measured 5-6:1 (a 45/0 instrument
//!   reading) reads as fog on a lit screen: white as bright as the GBC's, black a 35th of it.

/// The screen an Authentic picture is drawn on.
#[derive(Copy, Clone, PartialEq, Eq, Debug)]
pub enum Screen {
    /// The original Game Boy's yellow-green panel.
    Dmg,
    /// The Game Boy Pocket's grey-olive panel.
    Pocket,
    /// The Game Boy Light's panel, lit from behind in blue-green.
    Light,
    Gbc,
    Gba,
}

pub(crate) struct Look {
    /// A Game Boy's panel, behind and around the dots, in sRGB; a colour screen's lit
    /// white, linear.
    pub light: [f32; 3],
    /// A Game Boy's ink, in sRGB; a colour screen's black, linear.
    pub dark: [f32; 3],
    /// A colour screen's response, from the measured ramp's linear light to linear sRGB,
    /// column by column for the input's red, green and blue.
    pub response: [f32; 9],
    /// The power that takes each channel's measured ramp to linear light.
    pub gamma: [f32; 3],
    /// How far below black, as a share of the way to white, a colour screen draws a colour
    /// its response puts there.
    pub least: [f32; 3],
    /// How much of a colour screen's reflector sparkles through its colour filters: a tenth
    /// of the screen's pixels this much brighter, the rest a little darker.
    pub grain: f32,
    /// Game Boy (1) or colour (0), which ramp (0 GBA, 1 GBC), and how much the gaps between
    /// columns and rows darken.
    pub lcd: [f32; 4],
    /// A Game Boy dot's ink: how much it gains as its grey darkens, what a white dot still
    /// holds, the share of each neighbour's ink a gap takes, and how dark the dots' shadow
    /// falls.
    pub ink: [f32; 4],
    /// How a Game Boy's ink and panel combine: the ink's contrast, the panel's light, and
    /// how much of it a dot takes away.
    pub glass: [f32; 3],
    /// The share of the last frame a pixel keeps each frame while it turns lighter, and
    /// while it turns darker: the LCD's slow response.
    pub ghost: [f32; 2],
}

/// The share of the last frame kept each frame by a pixel that settles with time constant
/// `ms`, at the Game Boy's 59.73 frames a second.
fn keep(ms: f32) -> f32 {
    (-1000.0 / 59.73 / ms).exp()
}

/// Each 5-bit code's light on the GBA and the GBC, in gamma 2.2: Pokefan531's measured ramps.
pub(crate) const RAMPS: [[u8; 32]; 2] = [
    [
        0, 3, 6, 10, 15, 25, 36, 50, 62, 71, 82, 92, 102, 109, 116, 124, 131, 138, 145, 152, 160,
        168, 176, 184, 193, 202, 211, 218, 229, 240, 249, 255,
    ],
    [
        0, 8, 15, 26, 37, 49, 67, 85, 97, 110, 121, 134, 140, 148, 154, 160, 170, 180, 188, 196,
        202, 207, 212, 217, 222, 228, 232, 237, 246, 252, 254, 255,
    ],
];

/// The ramps as a 32 by 1 RGBA texture: the GBA's in red, the GBC's in green.
pub(crate) fn ramp_texture() -> Vec<u8> {
    (0..32)
        .flat_map(|i| [RAMPS[0][i], RAMPS[1][i], 0, 255])
        .collect()
}

fn rgb(hex: u32) -> [f32; 3] {
    [16, 8, 0].map(|s| ((hex >> s) & 0xff) as f32 / 255.0)
}

fn linear(srgb: [f32; 3]) -> [f32; 3] {
    srgb.map(|c| c.powf(2.2))
}

/// One Game Boy model's settings in Harlequin's shader.
struct Dots {
    panel: u32,
    ink: u32,
    baseline_alpha: f32,
    grey_balance: f32,
    contrast: f32,
    screen_light: f32,
    pixel_opacity: f32,
    shadow_opacity: f32,
}

/// dmg-3x, brightened subtly for a backlit panel.
const DMG: Dots = Dots {
    panel: 0xa1a100,
    ink: 0x005aaa,
    baseline_alpha: 0.05,
    grey_balance: 2.6,
    contrast: 0.7,
    screen_light: 0.94,
    pixel_opacity: 0.9,
    shadow_opacity: 0.9,
};

/// gb-pocket-3x, brightened subtly for a backlit panel.
const POCKET: Dots = Dots {
    panel: 0xa6ac84,
    ink: 0x121922,
    baseline_alpha: 0.03,
    grey_balance: 3.5,
    contrast: 0.8,
    screen_light: 0.96,
    pixel_opacity: 0.95,
    shadow_opacity: 0.9,
};

/// The Pocket's settings, with the panel and ink that put its white and black on TWB64's
/// Light shades, #00b581 and #004f3b.
const LIGHT: Dots = Dots {
    panel: 0x00cb90,
    ink: 0x006550,
    ..POCKET
};

/// How much of a dot's ink its shadow carries, for every unit of the model's shadow
/// strength (softened so backlit play stays crisp and readable).
const SHADOW: f32 = 0.32;

/// The share of each neighbour's ink a gap between dots takes (dmg-3x's neighbour blending).
const GAP: f32 = 0.38;

impl Dots {
    fn look(&self, ghost: [f32; 2]) -> Look {
        Look {
            light: rgb(self.panel),
            dark: rgb(self.ink),
            response: [0.0; 9],
            gamma: [2.2; 3],
            least: [0.0; 3],
            grain: 0.0,
            lcd: [1.0, 0.0, 0.0, 0.0],
            ink: [
                3.0 / self.grey_balance,
                self.baseline_alpha,
                GAP,
                self.contrast * self.shadow_opacity * SHADOW,
            ],
            glass: [
                self.contrast,
                self.screen_light,
                self.contrast * self.pixel_opacity,
            ],
            ghost,
        }
    }
}

/// The GBC's warm sage-ivory white, lifted for comfortable backlit viewing.
fn gbc_white() -> [f32; 3] {
    linear(rgb(0xd4d9c8))
}

impl Screen {
    pub(crate) fn look(self) -> Look {
        match self {
            // The DMG's STN panel clears slowly and darkens faster (brickboy's 61 and 21 ms);
            // the Pocket's and the Light's answer about twice as fast. Nobody has measured them.
            Screen::Dmg => DMG.look([keep(61.0), keep(21.0)]),
            Screen::Pocket => POCKET.look([keep(30.0), keep(10.0)]),
            Screen::Light => LIGHT.look([keep(30.0), keep(10.0)]),
            // Balanced GBC Authentic: preserves the classic sage-ivory panel tint, dark
            // teal-black floor, and pixel grid without dimming the screen into murky grey.
            Screen::Gbc => {
                let (white, dark) = (gbc_white(), linear(rgb(0x162226)));
                Look {
                    light: white,
                    dark,
                    response: [
                        0.9420, 0.0575, 0.0916, 0.1092, 0.7680, 0.0781, -0.0512, 0.1745, 0.8303,
                    ],
                    gamma: [2.2, 2.2 * 0.86, 2.2 * 0.82],
                    least: [0, 1, 2].map(|i| -dark[i] / (white[i] - dark[i])),
                    grain: 0.012,
                    lcd: [0.0, 1.0, 0.30, 0.42],
                    ink: [0.0; 4],
                    glass: [0.0; 3],
                    ghost: [keep(16.0), keep(8.0)],
                }
            }
            // Balanced GBA Authentic: cool-ivory backlit white (~88% sRGB) and 65/35
            // Pokefan531-to-identity row-normalized matrix with crisp, subtle pixel gaps.
            Screen::Gba => {
                let white = linear(rgb(0xdbe8ee));
                let tint = [1.02, 0.97, 1.06];
                let response = [
                    0.9342, 0.0756, 0.1190, 0.1449, 0.7541, 0.1585, -0.0791, 0.1703, 0.7225,
                ];
                Look {
                    light: white,
                    dark: [0, 1, 2].map(|i| white[i] / 38.0 * tint[i]),
                    response,
                    gamma: [2.2; 3],
                    least: [0.0; 3],
                    grain: 0.0,
                    lcd: [0.0, 0.0, 0.26, 0.16],
                    ink: [0.0; 4],
                    glass: [0.0; 3],
                    ghost: [keep(20.0), keep(10.0)],
                }
            }
        }
    }
}
