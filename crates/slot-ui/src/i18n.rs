//! Bilingual localization (`English` & `Español`) for `slot.apex`.

use slot_store::Language;

/// Translates an English UI label into the active language.
pub fn tr(lang: Language, en: &'static str) -> &'static str {
    if lang == Language::English {
        return en;
    }
    match en {
        // Main & In-game menus
        "Resume" => "Continuar",
        "States" => "Estados",
        "Screenshots" => "Capturas",
        "Cheats" => "Trucos",
        "Disable All Cheats" => "Desactivar Trucos",
        "Achievements" => "Logros",
        "Swap Cart" => "Cambiar Cartucho",
        "Settings" => "Ajustes",
        "Exit Game" => "Salir del Juego",
        "Guide" => "Guía",
        "Save State" => "Guardar Estado",
        "Load State" => "Cargar Estado",
        "Undo Save" => "Deshacer Guardado",
        "Undo Load" => "Deshacer Carga",
        "Reset Game" => "Reiniciar Juego",
        "Search" => "Buscar",
        "Pick for Me" => "Elegir por Mí",
        "Playtime" => "Tiempo de Juego",
        // Settings sections
        "General" => "General",
        "Screen" => "Pantalla",
        "Sound" => "Audio",
        "Gameplay" => "Jugabilidad",
        "Controls" => "Controles",
        "Shortcuts" => "Atajos",
        "Network" => "Red",
        "System" => "Sistema",
        "About" => "Acerca de",
        "Date & Time" => "Fecha y Hora",
        "Look" => "Apariencia",
        // Display & Smoothness
        "Refresh Rate" => "Frecuencia",
        "Auto (120 Hz)" => "Auto (120 Hz)",
        "Match Game (59.7 Hz)" => "Nativo (59.7 Hz)",
        "60 Hz (Power Save)" => "60 Hz (Ahorro)",
        "120 Hz BFI" => "BFI 120 Hz",
        "Calibration" => "Calibración",
        "Custom Shader" => "Shader Personalizado",
        "Test Card" => "Carta de Ajuste",
        "Super Game Boy" => "Super Game Boy",
        "Brightness" => "Brillo",
        "Blue Light" => "Luz Azul",
        "Saturation" => "Saturación",
        "Contrast" => "Contraste",
        "Colour Correction" => "Color",
        "Frame Blending" => "Suavizado",
        "Reflection" => "Reflejo",
        "Scale" => "Escala",
        "Stretch" => "Estirar",
        "Bezel" => "Marco",
        "Overlay" => "Superposición",
        // Boot Video
        "Boot Video" => "Video de Inicio",
        "Boot Video File" => "Archivo de Video",
        "Boot Video Volume" => "Volumen de Video",
        "Always" => "Siempre",
        "Shelf Only" => "Solo Estante",
        "Match System" => "Como el Sistema",
        "Muted" => "Silencio",
        "Random" => "Aleatorio",
        // Audio & Haptics
        "Mono Sound" => "Sonido Mono",
        "Auto (Speaker)" => "Auto (Altavoz)",
        "Speaker EQ" => "Audio Altavoz",
        "Flat" => "Plano",
        "SP Clarity" => "Claridad",
        "Warm" => "Cálido",
        "Volume Boost" => "Volumen Extra",
        "Bluetooth Audio" => "Audio Bluetooth",
        "Bluetooth" => "Bluetooth",
        "Pair / Connect" => "Conectar",
        "Forget" => "Olvidar",
        "Scan" => "Buscar",
        "Shelf Music" => "Música del Estante",
        "Music Volume" => "Volumen de Música",
        "Menu Haptics" => "Háptica de Menú",
        "Rumble" => "Vibración",
        "Rumble Level" => "Nivel de Vibración",
        "Low" => "Bajo",
        "Medium" => "Medio",
        "High" => "Alto",
        // Power & Sleep
        "Power Profile" => "Rendimiento",
        "Performance" => "Rendimiento",
        "Balanced (Auto)" => "Equilibrado",
        "Balanced" => "Equilibrado",
        "Max Battery" => "Equilibrado",
        "Max Performance" => "Máximo",
        "Max" => "Máximo",
        "Speaker Audio" => "Audio Altavoz",
        "Clarity" => "Claridad",
        "LED" => "LED",
        "Show FPS" => "Mostrar FPS",
        "Back" => "Volver",
        "Change" => "Cambiar",
        "Open" => "Abrir",
        "Set" => "Fijar",
        "Clear" => "Borrar",
        "Reset All" => "Restablecer",
        "No cheats for this game" => "Sin trucos para este juego",
        "Show" => "Mostrar",
        "Hide" => "Ocultar",
        "Both" => "Ambos",
        "Icon" => "Icono",
        "Percentage" => "Porcentaje",
        "One Shelf" => "Un estante",
        "Shelves" => "Estantes",
        "Classic" => "Clásico",
        "Full Screen" => "Completa",
        "Fit" => "Ajustar",
        "Integer" => "Entera",
        "SP Screen" => "Marco SP",
        "Mix" => "Mezcla",
        "Ghosting" => "Estela",
        "Undo Reset" => "Deshacer reinicio",
        "Hardware Sleep" => "Suspensión Real",
        "Sleep Timeout" => "Tiempo Suspensión",
        "Idle Throttle" => "Ahorro en Espera",
        "USB Quiet Mode" => "USB Silencioso",
        // Rewind
        "Rewind" => "Rebobinar",
        "Rewind Buffer" => "Búfer Rebobinado",
        "Rewind Speed" => "Vel. Rebobinado",
        // QoL & Common
        "Language" => "Idioma",
        "Clean Titles" => "Títulos Limpios",
        "Cart Wear" => "Desgaste Cartucho",
        "Show Hidden" => "Mostrar Ocultos",
        "Default Cores" => "Núcleos por Defecto",
        "Per-Game Screen" => "Pantalla por Juego",
        "All" => "Todos",
        "Locked" => "Bloqueados",
        "Unlocked" => "Desbloqueados",
        "On" => "Sí",
        "Off" => "No",
        "Restart" => "Reiniciar",
        "Power Off" => "Apagar",
        "No games found" => "Sin juegos",
        "No achievements cached" => "Sin logros en caché",
        "RetroAchievements" => "RetroAchievements",
        "Sign In" => "Iniciar Sesión",
        "Username" => "Usuario",
        "Password" => "Contraseña",
        "Hide Game" => "Ocultar Juego",
        "Show Game" => "Mostrar Juego",
        // Full Console QuickMenu & Apex Menu
        "Apex" => "Apex",
        "Shelf" => "Estante",
        "Tools" => "Herramientas",
        "Theme" => "Tema",
        "Wallpaper" => "Fondo",
        "Wallpaper Tint" => "Tinte Fondo",
        "Shelf Mode" => "Modo Estante",
        "Recents" => "Recientes",
        "Game Titles" => "Títulos",
        "Kid Mode" => "Modo Infantil",
        "Kid Shelf" => "Estante Infantil",
        "Wi-Fi" => "Wi-Fi",
        "Nickname" => "Apodo",
        "Lid Power Off" => "Apagar Tapa",
        "Battery Display" => "Batería",
        "Check for Updates" => "Actualizar",
        "Fast Forward" => "Rápido",
        "Fast Forward Sound" => "Audio Rápido",
        "Left Stick as D-Pad" => "Stick D-Pad",
        "Resume on Insert" => "Auto-reanudar",
        "Resume on Power On" => "Reanudar Inicio",
        "Color Correction" => "Color",
        "Shader" => "Shader",
        "Model" => "Modelo",
        "Palette" => "Paleta",
        "Collections" => "Colecciones",
        "In-Game" => "En Juego",
        "Previous Shelf" => "Ant. Estante",
        "Next Shelf" => "Sig. Estante",
        "Favorite" => "Favorito",
        "Remove Recent" => "Quitar Reciente",
        "Technical HUD" => "Mostrar FPS",
        "LED Mode" => "LED Nocturno",
        "Normal" => "Normal",
        "Night Off" => "Apagado",
        "Auto-Save SRAM" => "Autoguardado SRAM",
        "Soft-Patch (.ips)" => "Parches (.ips/.ups)",
        "Refresh Mode" => "Modo Frecuencia",
        "Restarting" => "Reiniciando",
        "Powering Down" => "Apagando",
        "Repairing SD Card" => "Reparando SD",
        "Dark" => "Oscuro",
        "Light" => "Claro",
        "Auto" => "Auto",
        _ => en,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_returns_identity_and_spanish_translates_core_terms() {
        assert_eq!(tr(Language::English, "Boot Video"), "Boot Video");
        assert_eq!(tr(Language::Spanish, "Boot Video"), "Video de Inicio");
        assert_eq!(tr(Language::Spanish, "Cheats"), "Trucos");
        assert_eq!(tr(Language::Spanish, "Achievements"), "Logros");
        assert_eq!(tr(Language::Spanish, "Rewind"), "Rebobinar");
        assert_eq!(tr(Language::Spanish, "Refresh Rate"), "Frecuencia");
    }

    #[test]
    fn bundled_font_renders_spanish_accented_glyphs() {
        let font = crate::text::label_font().expect("bundled label font");
        for ch in [
            'á', 'é', 'í', 'ó', 'ú', 'ü', 'ñ', 'Á', 'É', 'Í', 'Ó', 'Ú', 'Ü', 'Ñ', '¿', '¡',
        ] {
            let (metrics, _) = font.rasterize(ch, 16.0);
            assert!(
                metrics.width > 0 && metrics.height > 0,
                "missing glyph for '{ch}' in bundled font"
            );
        }
    }
}
