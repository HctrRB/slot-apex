#!/usr/bin/env python3
"""
Generate the built-in slot.apex boot video (card/System/boot/default.slotvid).

Format: SLVD v1
  Header (32 bytes, little-endian):
    magic[4]         = b"SLVD"
    version: u8      = 1
    pixel_format: u8 = 1 (RGB565 LE)
    channels: u8     = 2 (stereo S16LE)
    flags: u8        = 0
    width: u16       = 720
    height: u16      = 480
    fps_num: u16     = 60
    fps_den: u16     = 1
    frame_count: u32
    sample_rate: u32 = 44100
    audio_raw_len: u32
    audio_comp_len: u32
  Frame table: frame_count * u32 (compressed byte length of each frame)
  Frame payloads: frame_count raw LZ4 blocks (lz4_flex::compress format: 4-byte LE uncompressed len? No: block-only or raw!)
    NOTE: slot.apex uses lz4_flex::compress_prepend_size / decompress_size_prepended OR raw block with known size.
    To be 100% compatible with Python `lz4.block.compress(raw, store_size=False)` and Rust `lz4_flex::decompress_into`,
    each frame stores a RAW LZ4 block with NO size prefix; the expected uncompressed size is always width*height*2!
    And audio stores a RAW LZ4 block with NO size prefix; the expected uncompressed size is audio_raw_len!
"""

import math
import os
import struct
import sys
import wave

try:
    import lz4.block
except ImportError:
    print("Missing python3-lz4. Run inside slot-apex-builder Docker container or pip install lz4.", file=sys.stderr)
    sys.exit(1)

try:
    from PIL import Image, ImageDraw, ImageFont
except ImportError:
    print("Missing pillow. Run inside slot-apex-builder Docker container or pip install pillow.", file=sys.stderr)
    sys.exit(1)


WIDTH = 720
HEIGHT = 480
FPS = 60
DURATION_SEC = 2.8
FRAMES = int(FPS * DURATION_SEC)
SAMPLE_RATE = 44100
CHANNELS = 2


def rgb_to_rgb565_bytes(img: Image.Image) -> bytes:
    """Convert an RGB PIL image directly to packed little-endian RGB565 bytes."""
    raw = img.tobytes()
    out = bytearray((len(raw) // 3) * 2)
    j = 0
    for i in range(0, len(raw), 3):
        r = raw[i]
        g = raw[i + 1]
        b = raw[i + 2]
        val = ((r & 0xF8) << 8) | ((g & 0xFC) << 3) | (b >> 3)
        out[j] = val & 0xFF
        out[j + 1] = (val >> 8) & 0xFF
        j += 2
    return bytes(out)


def ease_out_cubic(t: float) -> float:
    t = max(0.0, min(1.0, t))
    return 1.0 - (1.0 - t) ** 3


def ease_out_back(t: float) -> float:
    t = max(0.0, min(1.0, t))
    c1 = 1.70158
    c3 = c1 + 1.0
    return 1.0 + c3 * ((t - 1.0) ** 3) + c1 * ((t - 1.0) ** 2)


def find_font(size: int, bold: bool = False):
    candidates = [
        "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf" if bold else "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Bold.ttf" if bold else "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    ]
    for path in candidates:
        if os.path.exists(path):
            return ImageFont.truetype(path, size)
    return ImageFont.load_default()


def generate_audio(duration_sec: float) -> bytes:
    """Synthesize a crisp, nostalgic retro handheld crystalline startup chime."""
    total_samples = int(SAMPLE_RATE * duration_sec)
    pcm = bytearray(total_samples * CHANNELS * 2)

    # GBA-inspired warm ascending chord + crystalline sparkle chime
    notes = [
        (0.18, 523.25, 0.22, 0.70, -0.25),   # C5
        (0.28, 659.25, 0.22, 0.65, 0.10),    # E5
        (0.38, 783.99, 0.28, 0.60, 0.25),    # G5
        (0.50, 1046.50, 0.90, 0.75, 0.0),    # C6 (main bell)
        (0.50, 1567.98, 0.75, 0.25, 0.15),   # G6 overtone
        (0.82, 1318.51, 0.85, 0.35, -0.15),  # E6 shimmer
    ]

    # Subtle cartridge snap click at t=0.46s
    click_t = 0.46

    for i in range(total_samples):
        t = i / SAMPLE_RATE
        left = 0.0
        right = 0.0

        # Soft tactile cart click
        dt_click = t - click_t
        if 0.0 <= dt_click < 0.03:
            env = math.exp(-dt_click * 190.0)
            click = math.sin(2.0 * math.pi * (1400.0 - dt_click * 24000.0) * dt_click) * env * 0.22
            left += click
            right += click

        # Warm synth chimes
        for start, freq, decay, amp, pan in notes:
            dt = t - start
            if dt < 0.0:
                continue
            attack = min(1.0, dt / 0.012)
            env = attack * math.exp(-dt / decay)
            if env < 0.0005:
                continue
            # Fundamental + soft triangle-like 2nd harmonic
            sig = (
                math.sin(2.0 * math.pi * freq * dt)
                + 0.22 * math.sin(2.0 * math.pi * freq * 2.0 * dt) * math.exp(-dt * 4.5)
                + 0.08 * math.sin(2.0 * math.pi * freq * 3.0 * dt) * math.exp(-dt * 8.0)
            ) * env * amp * 0.30
            l_gain = math.sqrt(0.5 * (1.0 - pan))
            r_gain = math.sqrt(0.5 * (1.0 + pan))
            left += sig * l_gain
            right += sig * r_gain

        # Fade out cleanly in last 0.35s
        if t > duration_sec - 0.35:
            fade = max(0.0, (duration_sec - t) / 0.35)
            left *= fade
            right *= fade

        # Soft limiter
        l_s16 = max(-32767, min(32767, int(math.tanh(left) * 28000)))
        r_s16 = max(-32767, min(32767, int(math.tanh(right) * 28000)))
        struct.pack_into("<hh", pcm, i * 4, l_s16, r_s16)

    return bytes(pcm)


def render_frame(idx: int, font_title, font_sub) -> Image.Image:
    t = idx / FPS
    img = Image.new("RGB", (WIDTH, HEIGHT), (10, 11, 16))
    draw = ImageDraw.Draw(img)

    # Subtle ambient radial glow in center as chime hits
    glow_t = ease_out_cubic((t - 0.42) / 0.6)
    fade_out = 1.0
    if t > DURATION_SEC - 0.38:
        fade_out = max(0.0, (DURATION_SEC - t) / 0.38)

    # Crisp dark vignette backdrop with subtle horizontal scanlines
    bg_lum = int(14 + 12 * glow_t)
    draw.rectangle([0, 0, WIDTH, HEIGHT], fill=(int(bg_lum * 0.72), int(bg_lum * 0.78), int(bg_lum * 1.1)))
    for y in range(0, HEIGHT, 4):
        draw.line([(0, y), (WIDTH, y)], fill=(8, 9, 14), width=1)

    # Glowing halo ring behind cart
    if glow_t > 0.01:
        r_max = 180 + 55 * ease_out_cubic((t - 0.45) / 1.4)
        alpha = max(0.0, 1.0 - (t - 0.45) / 1.8) * fade_out
        if alpha > 0.01:
            col = (int(48 * alpha), int(92 * alpha), int(185 * alpha))
            cx, cy = WIDTH // 2, 188
            draw.ellipse([cx - r_max, cy - r_max * 0.42, cx + r_max, cy + r_max * 0.42], outline=col, width=2)

    # Geometric stylized cartridge dropping into slot
    drop = ease_out_back(min(1.0, t / 0.50))
    cart_y = int(-150 + drop * (132 + 150))
    cart_w, cart_h = 148, 108
    cart_x = (WIDTH - cart_w) // 2

    # Drop shadow
    shadow_alpha = ease_out_cubic(min(1.0, t / 0.46)) * fade_out
    if shadow_alpha > 0.02:
        draw.rounded_rectangle(
            [cart_x + 6, 250, cart_x + cart_w - 6, 264],
            radius=7,
            fill=(int(4 * shadow_alpha), int(6 * shadow_alpha), int(12 * shadow_alpha)),
        )

    # Cartridge body (metallic slate indigo)
    draw.rounded_rectangle(
        [cart_x, cart_y, cart_x + cart_w, cart_y + cart_h],
        radius=12,
        fill=(44, 48, 66),
        outline=(118, 130, 168),
        width=3,
    )
    # Grip ridges
    for gx in range(18, cart_w - 18, 12):
        draw.rectangle([cart_x + gx, cart_y + 6, cart_x + gx + 4, cart_y + 13], fill=(64, 70, 94))
    # Inner label recess (emerald-to-indigo accent strip)
    lx0, ly0, lx1, ly1 = cart_x + 14, cart_y + 24, cart_x + cart_w - 14, cart_y + cart_h - 14
    draw.rounded_rectangle([lx0, ly0, lx1, ly1], radius=6, fill=(24, 30, 48), outline=(88, 108, 160), width=2)
    # Accent stripe across label
    draw.rectangle([lx0 + 6, ly0 + 10, lx1 - 6, ly0 + 26], fill=(232, 71, 63))
    draw.rectangle([lx0 + 6, ly0 + 30, lx1 - 24, ly0 + 42], fill=(250, 198, 72))
    draw.rectangle([lx0 + 6, ly0 + 46, lx1 - 44, ly0 + 54], fill=(68, 212, 162))

    # Metallic sheen sweep across cartridge (0.55s -> 1.15s)
    if 0.50 <= t <= 1.25:
        p = (t - 0.50) / 0.75
        sx = int(cart_x - 30 + p * (cart_w + 60))
        draw.line([(sx, cart_y + 4), (sx - 24, cart_y + cart_h - 4)], fill=(215, 226, 255), width=6)

    # Wordmark: "slot." in crisp white + "apex" in accent coral-red
    title_alpha = ease_out_cubic((t - 0.48) / 0.42) * fade_out
    if title_alpha > 0.01:
        w1 = draw.textbbox((0, 0), "slot.", font=font_title)
        w2 = draw.textbbox((0, 0), "apex", font=font_title)
        total_w = (w1[2] - w1[0]) + (w2[2] - w2[0]) + 4
        tx = (WIDTH - total_w) // 2
        ty = 290 + int((1.0 - ease_out_cubic((t - 0.48) / 0.42)) * 14)

        c_white = (int(245 * title_alpha), int(247 * title_alpha), int(252 * title_alpha))
        c_coral = (int(240 * title_alpha), int(84 * title_alpha), int(76 * title_alpha))
        draw.text((tx, ty), "slot.", font=font_title, fill=c_white)
        draw.text((tx + (w1[2] - w1[0]) + 4, ty), "apex", font=font_title, fill=c_coral)

    # Subtitle
    sub_alpha = ease_out_cubic((t - 0.78) / 0.45) * fade_out
    if sub_alpha > 0.01:
        sub = "ANBERNIC RG SP  ·  120 HZ  ·  DEFINITIVE EDITION"
        sb = draw.textbbox((0, 0), sub, font=font_sub)
        sx = (WIDTH - (sb[2] - sb[0])) // 2
        c_sub = (int(156 * sub_alpha), int(168 * sub_alpha), int(198 * sub_alpha))
        draw.text((sx, 368), sub, font=font_sub, fill=c_sub)

    # Apply global fade-out near end
    if fade_out < 0.999:
        black = Image.new("RGB", (WIDTH, HEIGHT), (0, 0, 0))
        img = Image.blend(black, img, fade_out)

    return img


def main():
    out_path = sys.argv[1] if len(sys.argv) > 1 else "card/System/boot/default.slotvid"
    os.makedirs(os.path.dirname(os.path.abspath(out_path)), exist_ok=True)

    font_title = find_font(62, bold=True)
    font_sub = find_font(16, bold=True)

    frame_sizes = []
    frame_payloads = []
    for i in range(FRAMES):
        img = render_frame(i, font_title, font_sub)
        raw565 = rgb_to_rgb565_bytes(img)
        comp = lz4.block.compress(raw565, store_size=False)
        frame_sizes.append(len(comp))
        frame_payloads.append(comp)

    raw_audio = generate_audio(DURATION_SEC)
    comp_audio = lz4.block.compress(raw_audio, store_size=False)

    header = struct.pack(
        "<4sBBBBHHHHIIII",
        b"SLVD",
        1,              # version
        1,              # pixel_format: RGB565 LE
        CHANNELS,       # stereo
        0,              # flags
        WIDTH,
        HEIGHT,
        FPS,
        1,              # fps_den
        FRAMES,
        SAMPLE_RATE,
        len(raw_audio),
        len(comp_audio),
    )
    assert len(header) == 32, f"Expected 32-byte header, got {len(header)}"

    with open(out_path, "wb") as f:
        f.write(header)
        for sz in frame_sizes:
            f.write(struct.pack("<I", sz))
        for payload in frame_payloads:
            f.write(payload)
        f.write(comp_audio)

    total_kb = os.path.getsize(out_path) / 1024.0
    print(f"Generated {out_path}: {WIDTH}x{HEIGHT}@{FPS}fps, {FRAMES} frames, {len(raw_audio)} audio bytes, {total_kb:.1f} KB")


if __name__ == "__main__":
    main()
