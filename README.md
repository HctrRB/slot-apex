# slot.apex

**The definitive community-powered Game Boy / GBC / GBA frontend for the Anbernic RG SP (720×480, BaseOS).**

Built on [`pvaibhav/slot`](https://github.com/pvaibhav/slot) (`slotty`), synced with upstream [`slot-cfw/slot`](https://github.com/slot-cfw/slot) **`v1.16.2`**, and synthesizing the strongest hardware-verified features from **108+ community forks** (see [`FORK_AUDIT.md`](FORK_AUDIT.md)).

> Drop-in compatible with existing `slot` / `slotty` SD2 cards — keeps `System/slot` and all `Games/`, `Saves/`, `States/`, `Labels/`, `BIOS/`, and `Config/` folders intact.

---

## Highlights (ES / EN)

- **Boot Video on Power-On (`SLVD` v1 + optional `ffmpeg` pipe):** Ships with a crisp 720×480 @ 60 fps startup animation (`System/boot/default.slotvid`) with synthesized stereo chime, `Always` / `Shelf Only` / `Off`, `Random` non-repeating picker, instant skip (`A`/`B`/`START`/`MENU`), and 200 ms fade-out.
- **Gamebit Boot Video Studio:** Convert **any** `.mp4`, `.webm`, `.mov`, or `.gif` into a native 720×480 RGB565 + LZ4 `.slotvid` **right in your phone/PC browser** — no `ffmpeg` needed on the handheld!
- **Cheats Everywhere:** `Cheats.pack` + per-game `.cht` files on `arqGBA`, `mGBA`, and `Gambatte` (`retro_cheat_set` confirmed present in pinned Gambatte source!), plus `disable_all` helper and Gamebit Cheats Manager.
- **RetroAchievements + Full Rewind Preservation:** Softcore achievements online & offline with holographic cart seals, offline Achievement Viewer model (`All`/`Locked`/`Unlocked`), safe token-only credential storage, and **Rewind fully active** (configurable `16`/`32`/`64 MB` buffer and `1x`/`1.5x`/`2x` speed; rewinding safely resets partial triggers without disabling RA).
- **120 Hz Smoothness & Visuals:** Hardware-verified RG SP (`rg34xxsp_v1`) 120 Hz mode, `Match Game (59.7 Hz)` / `60 Hz (Power Save)`, opt-in `120 Hz BFI`, Authentic LCD shaders (DMG/Pocket/Light/GBC/GBA), 3×1D LUT panel colour calibration, custom single-pass `.glsl`/`.glslp` shader loader (`Shaders/`), standardized Clean Titles, and optional playtime-driven Cart Wear.
- **Audio & Haptics:** Real-time zero-allocation Audio DSP (Mono Mixdown `Auto`/`Always`/`Off`, Speaker EQ `Flat`/`SP Clarity`/`Warm`, Volume Boost `0`/`+3`/`+6 dB` with `tanh` soft limiter), Dynamic Audio Rate Control (±0.5%), BlueZ + BlueALSA Bluetooth helper (`slotbt.sh`), USB-C audio, ambient shelf WAV BGM (`Music/BGM/`), and Rumble intensity scaling (`Off`/`Low`/`Medium`/`High`).
- **Performance & Power Efficiency:** Ported real **Hardware Suspend-to-RAM** (`slowphase/slot.advance`: `os_sleep=0`, `sunxi-rtc` wake alarm, ~2%/hr standby vs ~7% software standby), unused USB host controller quiet-down (`ohci1-3`/`ehci1-3`), `arqGBA` default GBA core, Power Profiles (`Balanced` / `Max Battery` / `Max Performance`), and shelf idle GPU throttling.
- **100% Preserved & Expanded Gamebit (`http://slot.local`):** Keeps all original ROM, Save, Label, Cart Studio, Boot Logo, Guide, Wallpaper, and File Manager routes while adding **Boot Video Studio**, **slot.apex Center** (120 Hz/BFI, Audio DSP, Hardware Sleep, Power Profile, Rewind, Cheats, RetroAchievements, Shaders, BGM, BIOS Checklist, Playtime, Sanitized Backup ZIP), and **EN/ES language toggle**.
- **Bilingual (`English` & `Español`):** Both Gamebit and the `slot-ui` i18n layer (with verified Spanish glyph coverage `áéíóúüñ¿¡` in the bundled font).

## Building & Packaging

Requires Docker (x86_64 host cross-compiling to `aarch64-unknown-linux-gnu` on Debian Bullseye / glibc 2.31 — matching Anbernic RG SP BaseOS):

```bash
docker build -t slot-apex-builder:latest -f docker/Dockerfile.builder docker
./tools/docker-dev.sh python3 tools/gen_boot_video.py card/System/boot/default.slotvid
./tools/docker-dev.sh bash tools/cross-build-cores.sh all
./tools/docker-dev.sh bash -c "cd web && bun install --frozen-lockfile && bun run type-check && bun run test && bun run build"
./tools/docker-dev.sh cargo build --profile device --target aarch64-unknown-linux-gnu --target-dir target-device -p slot --no-default-features --features device
./tools/docker-dev.sh bash tools/package-apex.sh
```

See [`INSTALL_RGSP.md`](INSTALL_RGSP.md) for SD card installation instructions in Spanish and English.

## Credits & License

Licensed under **GPL-3.0-or-later**. See [`FORK_AUDIT.md`](FORK_AUDIT.md) and `System/licenses/` for full upstream credits, patches, and corresponding GPL source archives.
