# Instalar `slot.apex` en Anbernic RG SP / Install Guide

## Español (Anbernic RG SP — BaseOS)

`slot.apex` es un reemplazo directo (*drop-in*) de `slot` / `slotty`. Mantiene el binario `System/slot` y toda tu estructura de tarjetas SD2 (`Games/`, `Saves/`, `States/`, `Labels/`, `Config/`, `BIOS/`).

### 1. Requisitos
- **Anbernic RG SP** (720×480 3:2) con **BaseOS** en la tarjeta **SD1** (ver [slot-cfw.fyi](https://slot-cfw.fyi) si es una instalación desde cero).
- Tarjeta **SD2** formateada en **exFAT** (recomendado) o FAT32.
- ROMs **descomprimidas** (`.gba`, `.gb`, `.gbc` — no `.zip` ni `.7z`).

### 2. Instalación limpia o actualización
1. Apaga completamente la RG SP y conecta la tarjeta **SD2** a tu ordenador.
2. Descomprime `slot-apex-v1.16.2-h700.zip`.
3. **Actualización (manteniendo juegos, partidas y ajustes):** reemplaza solo la carpeta `System/` de tu SD2 por la carpeta `System/` del ZIP.
4. **Instalación nueva:** copia **todo el contenido** del ZIP en la raíz de tu SD2.
5. Copia tus juegos a `Games/GBA`, `Games/GBC` y `Games/GB`.
6. *(Opcional)* BIOS originales en `BIOS/`: `gba_bios.bin`, `gb_bios.bin`, `gbc_bios.bin`, `sgb_bios.bin`.
7. *(Opcional)* Trucos: coloca `Cheats.pack` en `Cheats/` o archivos `.cht` en `Cheats/GBA`, `Cheats/GBC`, `Cheats/GB`.
8. *(Opcional)* Video de inicio: `slot.apex` ya incluye `System/boot/default.slotvid`. Para añadir más videos, súbelos desde **Gamebit → Personalización → Video de inicio** (convierte cualquier `.mp4`/`.webm`/`.gif` desde el navegador) o pon archivos `.slotvid` en `Boot/`.
9. *(Opcional)* Shaders `.glsl`/`.glslp` en `Shaders/`, música ambiental `.wav` en `Music/BGM/`.
10. Expulsa la SD2 de forma segura, insértala y enciende la consola.

### 3. Gamebit (Gestión por Wi-Fi)
1. Conecta tu RG SP al Wi-Fi desde `General → Wi-Fi`.
2. Abre `Tools → Gamebit`.
3. Escanea el QR o abre `http://slot.local` desde tu móvil o PC.
4. Introduce el PIN mostrado en pantalla. Tendrás acceso a:
   - Todo el Gamebit clásico (ROMs, partidas, etiquetas, Cart Studio, guías, fondos, logo de inicio, gestor de archivos).
   - **Boot Video Studio** (conversor en el navegador a `.slotvid`).
   - **slot.apex Center** (120 Hz/BFI, audio DSP, suspensión real, perfiles de energía, trucos, RetroAchievements, shaders, BGM, BIOS, tiempo de juego, copia de seguridad ZIP sin credenciales y selector **EN/ES**).

### 4. RetroAchievements + Rebobinado
- Configura tu usuario y token de emulador desde **Gamebit → slot.apex Center → RetroAchievements** (o creando `Config/retroachievements.toml`).
- **El rebobinado (Rewind) sigue 100% activo** en modo Softcore: rebobinar reinicia de forma segura los disparadores parciales de logros sin desactivar RetroAchievements.

---

## English (Anbernic RG SP — BaseOS)

`slot.apex` is a drop-in replacement for `slot` / `slotty`, keeping `System/slot` and all existing SD2 folders intact.

1. Power off your RG SP and mount **SD2**.
2. Extract `slot-apex-v1.16.2-h700.zip`.
3. To **upgrade**, replace only `System/` on SD2 (your games, saves, states, and config stay untouched). For a **fresh install**, copy everything inside the archive to the root of SD2.
4. Drop unzipped ROMs into `Games/GBA`, `Games/GBC`, and `Games/GB`.
5. Optional extras: `BIOS/`, `Cheats/` (`Cheats.pack` or `.cht`), `Boot/` (`.slotvid`), `Shaders/` (`.glsl`/`.glslp`), `Music/BGM/` (`.wav`).
6. Open **Gamebit** (`Tools → Gamebit`) on `http://slot.local` to convert boot videos directly in your browser, manage cheats/shaders/BGM/RA, check BIOS files, toggle EN/ES, and download sanitized backup ZIPs.
