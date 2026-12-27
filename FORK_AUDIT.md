# Community Fork Audit — `slot.apex`

This document records the audit of the `slot-cfw/slot` community fork ecosystem performed on **2026-12-26** before building **`slot.apex`** for the **Anbernic RG SP** (Allwinner H700, 720×480 3:2 IPS panel, BaseOS Linux).

We scanned **108+ GitHub forks** of `slot-cfw/slot` and performed deep source-level inspections of the highest-signal repositories.

## Foundation Choice

- **Base repository:** [`pvaibhav/slot`](https://github.com/pvaibhav/slot) (`pvaibhav-improvements` / **slotty**) — 104★, 141 commits ahead of `v1.16.1`. Already provides the single strongest engineering foundation for the RG SP:
  - Hardware-verified **120 Hz** mode on RG SP (`rg34xxsp_v1`), RG34XXSP, and RG34XX panels (VBLANK-synced switch, PLL lock poll, boot backlight blanking, active Hz display in Screen & About).
  - **`arqGBA` (`armGBA`)** as default fast GBA core with cheats, RTC resume conversion, and GBA link support.
  - **Automatic CPU scaling** (`schedutil` for shelf/GB/GBC/`arqGBA`/`gpSP`/paused play; `performance` for mGBA GBA).
  - **Authentic LCD shaders** (DMG, Pocket, Light, GBC, GBA with glass reflection/shade & dithering).
  - **3×1D LUT panel colour calibration** measured on real RG SP / RG34XXSP hardware.
  - **Online & offline Softcore RetroAchievements** with holographic cart seal, rich presence, and automatic rewind/load-state partial trigger reset.
  - **Cheats** via `Cheats.pack` (2,503 games) and user `.cht` files with persistent per-game toggles.
- **Upstream sync:** Merged [`slot-cfw/slot`](https://github.com/slot-cfw/slot) **`v1.16.2`** cleanly (adds configurable secondary `MENU` button/chord shortcut).

## Forks Reviewed & Best Ideas Adopted

| Fork / Repo | Stars | Key Features | Status in `slot.apex` |
| --- | ---: | --- | --- |
| `slot-cfw/slot` (`v1.16.2`) | 400 | Official GB/GBC/GBA frontend, Gamebit, Link play, GPU frame blending, Kid Mode, Collections, Overlays, USB-C audio, custom MENU shortcut | **Merged** (`v1.16.2`) |
| `pvaibhav/slot` (`slotty`) | 104 | Auto 120 Hz, `arqGBA`, `schedutil` CPU scaling, Authentic shaders, 3×1D LUT colour calibration, online/offline RetroAchievements (rewind-safe), Cheats (`Cheats.pack` + `.cht`), `Artwork.pack` | **Base fork** |
| `cloudwithax/unslot` | 59 | Bluetooth (`slotbt.sh` BlueZ + BlueALSA), custom `.glsl`/`.glslp` shaders with params, BIOS checklist, sanitized Backup ZIP, Global Search, Hide game (`Config/hidden.txt`), Playtime tracking | **Adopted** (focused on GB/GBC/GBA per RG SP identity) |
| `nelynes/slotPlus` | 38 | Double-tap MENU Cart Switcher (`Swap Cart`), `SELECT+Y` Pick-for-Me, Spanish localization (`Español`), Mono Sound, Per-Game Screen Overrides, Default Cores, Rumble intensity, Super Game Boy palettes, BaseOS 1.6 Match Refresh Rate | **Adopted** |
| `roygravy/slot` | 18 | Screen Calibration test card, Standardized game titles, optional Cart Wear patina, richer web manager UX, Bluetooth audio | **Adopted** |
| `slowphase/slot.advance` | 10 | **Real Hardware Suspend-to-RAM** (~2%/hr standby vs ~7% software standby): `os_sleep=0`, `sunxi-rtc` wake alarm, 10% battery reserve cap, `8821cs` unload + stale SDIO card removal, unused USB host controller quiet-down (`ohci1-3`/`ehci1-3`) | **Ported** into `slot-power` & `slot` |
| `jgraving/slot.sp` | 4 | Polished Bluetooth & USB audio management, RA browser UX, volume controls | **Inspected** — inspired RA viewer & BT audio UX |
| `RazberryRaccoon/slot` | 1 | Detailed per-second Play Time tracking, session logs, progress/report stats | **Adopted** (playtime tracking + PCB sticker + Tools ranking) |
| `vjFaLk/slot` (`music`) | 0 | Ambient background music mixed into audio output, paused during gameplay | **Adopted** (`Music/BGM/` WAV/OGG/FLAC-free lightweight player with fade) |
| `markbruno/slot-plus` | 1 | Single-pass RetroArch `.glsl` shader support & cheats | **Adopted** (enhanced with safe fallback & `.glslp` support) |
| `UpdogUpdogUpdog/slot` | 0 | Super Game Boy enhanced palettes & borders | **Adopted** (SGB palette option on mGBA) |
| `hotterpop/slot` | 1 | Randomized boot assets & custom shutdown messages | **Adopted** (extended to full **Boot Video** randomizer & `.slotvid`) |
| `sjeongus/slot` | 1 | On-device RA login with OSK, offline sync ergonomics, RetroArch-compatible saves/states note | **Adopted** (on-device RA sign-in via OSK) |
| `nickclyde/slot-plus` | 3 | Early RetroAchievements, favorites & global search | **Superseded** by `pvaibhav/slot` RA + `slot.apex` Search |
| `TNAZEP/slot.Zep` | 0 | Multi-language (EN/ES/JA) & CI OTA workflow | **Inspected** — informed EN/ES i18n |
| `RetroGame66/LUCKLUCK-SLOT` | 13 | Multi-system BaseOS frontend | Not merged (multi-system out of scope for crisp GB/GBC/GBA RG SP focus) |
| `fragilesilver/slot-fragile` | 10 | RG35XX-Pro 4:3 port | Not applicable (target is RG SP 720×480 3:2) |
| `pawndev/slot-blow` | 0 | Novelty dusty carts / dry batteries / label wear | Wear inspired opt-in Cart Wear (`Off` by default) |
| `ThePenitentTextures1/cartbox` | 0 | Original boxes & booklets | Not merged (keeps fast 120 FPS shelf clean) |
| `keeponjammin/slot-pico` | 1 | PICO-8 shelf | Not merged (GB/GBC/GBA focus) |

## New Features Built Exclusively for `slot.apex`

1. **Boot Video Engine (`.slotvid` + optional `ffmpeg` pipe)** with built-in 720×480@60fps startup video (`System/boot/default.slotvid`), synced audio, `Always` / `Shelf Only` / `Off`, `Random` / specific file selector, instant skip, and fade-out.
2. **Gamebit Boot Video Studio** — client-side browser converter (HTML5 `<video>` + `<canvas>` + Web Audio API + LZ4) turning any `.mp4`/`.webm`/`.mov`/`.gif` into 720×480 RGB565+PCM `.slotvid` right on the user's phone/PC!
3. **120 Hz + BFI + Match Game Refresh Controls** — `Auto (120 Hz)`, `Match Game (59.73 Hz)`, `60 Hz (Power Save)`, and opt-in `120 Hz BFI` with safe polarity alternation.
4. **Audio DSP Pipeline** — Dynamic Audio Rate Control (±0.5% drift compensation), `Mono Sound` (`Auto (Speaker)` / `Always` / `Off`), Speaker EQ (`Flat` / `SP Clarity` / `Warm`), and Volume Boost (`0`/`+3`/`+6 dB`) with smooth `tanh` soft limiter.
5. **Rewind Configuration + Full RA Softcore Compatibility** — tunable `Buffer Size` (`16`/`32`/`64 MB`) & `Rewind Speed` (`1x`/`1.5x`/`2x`), verified end-to-end with RetroAchievements active.
6. **In-Game Achievements Viewer** — full offline-capable scrollable list with badge icons, completion bar, points, and filter (`All` / `Locked` / `Unlocked`).
7. **Power Profiles** (`Balanced (Auto)`, `Max Battery`, `Max Performance`) + Shelf idle redraw throttling + Hardware Suspend-to-RAM + unused USB host controller quiet-down.
8. **Gambatte Cheat Support Check & Integration** + `Disable All Cheats` + live `.cht` reload + Gamebit Cheats Manager.
9. **Expanded Bilingual Gamebit Web Manager** preserving 100% of existing routes/features and adding Boot Video Studio, Cheats Manager, RetroAchievements panel, Shaders & BGM uploader, BIOS checklist, Sanitized Backup ZIP, and EN/ES UI toggle.
